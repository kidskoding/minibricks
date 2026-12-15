//! API tokens for the server. Only a SHA-256 hash of each token is stored, so
//! a copy of the database can't be used to sign in.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, OnceLock};

use datafusion::common::{DataFusionError, Result, exec_err, plan_err};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::db::{self, check_label, db_err};

const PREFIX: &str = "mbk_";

const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS tokens (
        name TEXT PRIMARY KEY,
        hash TEXT NOT NULL UNIQUE,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        last_used_at TEXT
    );
";

#[derive(Debug)]
pub struct Tokens {
    db: Mutex<Connection>,
    /// The hash of the token in the link `minibricks serve` prints. It's never
    /// stored, so it stops working when the server does.
    session: OnceLock<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TokenInfo {
    pub name: String,
    pub created_at: String,
    pub last_used_at: Option<String>,
}

impl Tokens {
    /// Opens the token list in the warehouse at `root`.
    pub fn open(root: &Path) -> Result<Self> {
        let db = db::open(root)?;
        db.execute_batch(MIGRATION).map_err(db_err)?;
        Ok(Self {
            db: Mutex::new(db),
            session: OnceLock::new(),
        })
    }

    /// Makes a new token and returns it. This is the only time the token
    /// itself is available.
    pub fn create(&self, name: &str) -> Result<String> {
        check_label("token", name)?;
        let token = generate()?;
        let inserted = self
            .db()?
            .execute(
                "INSERT OR IGNORE INTO tokens (name, hash) VALUES (?1, ?2)",
                params![name, hash(&token)],
            )
            .map_err(db_err)?;
        if inserted == 0 {
            return plan_err!("a token named '{name}' already exists");
        }
        Ok(token)
    }

    /// Makes the token for this server's sign-in link. It works alongside the
    /// stored tokens until the process exits, and can only be made once.
    pub fn start_session(&self) -> Result<String> {
        let token = generate()?;
        if self.session.set(hash(&token)).is_err() {
            return exec_err!("the session token was already made");
        }
        Ok(token)
    }

    pub fn list(&self) -> Result<Vec<TokenInfo>> {
        let db = self.db()?;
        let mut statement = db
            .prepare("SELECT name, created_at, last_used_at FROM tokens ORDER BY name")
            .map_err(db_err)?;
        statement
            .query_map([], |row| {
                Ok(TokenInfo {
                    name: row.get(0)?,
                    created_at: row.get(1)?,
                    last_used_at: row.get(2)?,
                })
            })
            .and_then(|rows| rows.collect())
            .map_err(db_err)
    }

    /// Deletes a token. Returns false if there was no token with that name.
    pub fn revoke(&self, name: &str) -> Result<bool> {
        let deleted = self
            .db()?
            .execute("DELETE FROM tokens WHERE name = ?1", [name])
            .map_err(db_err)?;
        Ok(deleted > 0)
    }

    /// Checks a token someone sent and notes that it was used.
    pub fn verify(&self, token: &str) -> Result<bool> {
        if !token.starts_with(PREFIX) {
            return Ok(false);
        }
        let hash = hash(token);
        if self.session.get() == Some(&hash) {
            return Ok(true);
        }
        let db = self.db()?;
        let found: Option<i64> = db
            .query_row("SELECT 1 FROM tokens WHERE hash = ?1", [&hash], |row| {
                row.get(0)
            })
            .optional()
            .map_err(db_err)?;
        if found.is_none() {
            return Ok(false);
        }
        // Writing on every request would make each one wait on a disk sync,
        // so the time is only updated once a minute.
        db.execute(
            "UPDATE tokens SET last_used_at = CURRENT_TIMESTAMP
             WHERE hash = ?1
             AND (last_used_at IS NULL OR last_used_at < datetime('now', '-1 minute'))",
            [&hash],
        )
        .map_err(db_err)?;
        Ok(true)
    }

    fn db(&self) -> Result<MutexGuard<'_, Connection>> {
        self.db
            .lock()
            .map_err(|_| DataFusionError::Execution("the token database lock is poisoned".into()))
    }
}

fn generate() -> Result<String> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)
        .map_err(|e| DataFusionError::Execution(format!("couldn't make a token: {e}")))?;
    Ok(format!("{PREFIX}{}", hex::encode(secret)))
}

fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_token_works_until_it_is_revoked() {
        let dir = tempfile::tempdir().unwrap();
        let tokens = Tokens::open(dir.path()).unwrap();
        assert!(tokens.list().unwrap().is_empty());

        let token = tokens.create("laptop").unwrap();
        assert!(token.starts_with(PREFIX));
        assert!(tokens.verify(&token).unwrap());
        assert!(!tokens.verify(&format!("{token}0")).unwrap());

        assert!(tokens.revoke("laptop").unwrap());
        assert!(!tokens.verify(&token).unwrap());
        assert!(!tokens.revoke("laptop").unwrap());
    }

    #[test]
    fn names_are_unique() {
        let dir = tempfile::tempdir().unwrap();
        let tokens = Tokens::open(dir.path()).unwrap();

        tokens.create("laptop").unwrap();
        let err = tokens.create("laptop").unwrap_err();

        assert!(err.to_string().contains("already exists"), "{err}");
    }

    #[test]
    fn only_the_hash_is_stored() {
        let dir = tempfile::tempdir().unwrap();
        let tokens = Tokens::open(dir.path()).unwrap();
        let token = tokens.create("laptop").unwrap();

        let stored: String = tokens
            .db()
            .unwrap()
            .query_row("SELECT hash FROM tokens", [], |row| row.get(0))
            .unwrap();

        assert_ne!(stored, token);
        assert_eq!(stored, hash(&token));
    }

    #[test]
    fn the_session_token_works_but_is_not_stored() {
        let dir = tempfile::tempdir().unwrap();
        let tokens = Tokens::open(dir.path()).unwrap();

        let token = tokens.start_session().unwrap();

        assert!(token.starts_with(PREFIX));
        assert!(tokens.verify(&token).unwrap());
        assert!(tokens.list().unwrap().is_empty());
        assert!(tokens.start_session().is_err());
        assert!(!Tokens::open(dir.path()).unwrap().verify(&token).unwrap());
    }

    #[test]
    fn list_shows_names_and_when_they_were_used() {
        let dir = tempfile::tempdir().unwrap();
        let tokens = Tokens::open(dir.path()).unwrap();
        let token = tokens.create("laptop").unwrap();
        tokens.create("ci").unwrap();
        tokens.verify(&token).unwrap();

        let list = tokens.list().unwrap();

        assert_eq!(
            list.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["ci", "laptop"]
        );
        assert!(list[0].last_used_at.is_none());
        assert!(list[1].last_used_at.is_some());
    }
}
