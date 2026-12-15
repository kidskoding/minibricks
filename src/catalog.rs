//! Catalogs, schemas and tables, three levels deep like Databricks' Unity
//! Catalog. Names live in a SQLite database at the root of the warehouse and
//! each table's data is a Delta table at `<root>/<catalog>/<schema>/<table>`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use datafusion::arrow::datatypes::Schema;
use datafusion::catalog::{CatalogProvider, CatalogProviderList, SchemaProvider, TableProvider};
use datafusion::common::{DataFusionError, Result, exec_err, plan_err};
use datafusion::datasource::TableType;
use deltalake::kernel::engine::arrow_conversion::TryIntoKernel;
use deltalake::kernel::{StructType, Version};
use deltalake::operations::create::CreateBuilder;
use deltalake::protocol::SaveMode;
use deltalake::{DeltaTable, ensure_table_uri, open_table};
use rusqlite::{Connection, OptionalExtension, params};

use crate::db::{self, db_err};

pub const DEFAULT_CATALOG: &str = "main";
pub const DEFAULT_SCHEMA: &str = "default";

const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS catalogs (
        name TEXT PRIMARY KEY,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );
    CREATE TABLE IF NOT EXISTS schemas (
        catalog TEXT NOT NULL REFERENCES catalogs (name),
        name TEXT NOT NULL,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        PRIMARY KEY (catalog, name)
    );
    CREATE TABLE IF NOT EXISTS tables (
        catalog TEXT NOT NULL,
        schema TEXT NOT NULL,
        name TEXT NOT NULL,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        PRIMARY KEY (catalog, schema, name),
        FOREIGN KEY (catalog, schema) REFERENCES schemas (catalog, name)
    );
";

#[derive(Debug)]
pub struct Store {
    root: PathBuf,
    db: Mutex<Connection>,
}

impl Store {
    /// Opens the warehouse at `root`, creating it with the `main.default`
    /// schema the first time.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        let db = db::open(&root)?;
        db.execute_batch(MIGRATION)
            .and_then(|()| {
                db.execute(
                    "INSERT OR IGNORE INTO catalogs (name) VALUES (?1)",
                    [DEFAULT_CATALOG],
                )?;
                db.execute(
                    "INSERT OR IGNORE INTO schemas (catalog, name) VALUES (?1, ?2)",
                    [DEFAULT_CATALOG, DEFAULT_SCHEMA],
                )
            })
            .map_err(db_err)?;
        Ok(Self {
            root,
            db: Mutex::new(db),
        })
    }

    pub fn catalogs(&self) -> Result<Vec<String>> {
        self.names("SELECT name FROM catalogs ORDER BY name", params![])
    }

    pub fn schemas(&self, catalog: &str) -> Result<Vec<String>> {
        self.names(
            "SELECT name FROM schemas WHERE catalog = ?1 ORDER BY name",
            params![catalog],
        )
    }

    pub fn tables(&self, catalog: &str, schema: &str) -> Result<Vec<String>> {
        self.names(
            "SELECT name FROM tables WHERE catalog = ?1 AND schema = ?2 ORDER BY name",
            params![catalog, schema],
        )
    }

    pub fn catalog_exists(&self, catalog: &str) -> Result<bool> {
        self.exists("SELECT 1 FROM catalogs WHERE name = ?1", params![catalog])
    }

    pub fn schema_exists(&self, catalog: &str, schema: &str) -> Result<bool> {
        self.exists(
            "SELECT 1 FROM schemas WHERE catalog = ?1 AND name = ?2",
            params![catalog, schema],
        )
    }

    pub fn table_exists(&self, catalog: &str, schema: &str, table: &str) -> Result<bool> {
        self.exists(
            "SELECT 1 FROM tables WHERE catalog = ?1 AND schema = ?2 AND name = ?3",
            params![catalog, schema, table],
        )
    }

    pub fn create_catalog(&self, catalog: &str) -> Result<()> {
        check_name(catalog)?;
        if self.catalog_exists(catalog)? {
            return plan_err!("catalog '{catalog}' already exists");
        }
        self.db()?
            .execute("INSERT INTO catalogs (name) VALUES (?1)", [catalog])
            .map_err(db_err)?;
        Ok(())
    }

    pub fn create_schema(&self, catalog: &str, schema: &str) -> Result<()> {
        check_name(schema)?;
        if !self.catalog_exists(catalog)? {
            return plan_err!("catalog '{catalog}' doesn't exist");
        }
        if self.schema_exists(catalog, schema)? {
            return plan_err!("schema '{catalog}.{schema}' already exists");
        }
        self.db()?
            .execute(
                "INSERT INTO schemas (catalog, name) VALUES (?1, ?2)",
                [catalog, schema],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Drops an empty schema, or with `cascade` a schema and all its tables.
    pub fn drop_schema(&self, catalog: &str, schema: &str, cascade: bool) -> Result<()> {
        let tables = self.tables(catalog, schema)?;
        if !tables.is_empty() && !cascade {
            return plan_err!(
                "schema '{catalog}.{schema}' still has tables. Drop them first or use CASCADE."
            );
        }
        for table in tables {
            self.drop_table(catalog, schema, &table)?;
        }
        remove_dir_if_present(&self.root.join(catalog).join(schema))?;
        self.db()?
            .execute(
                "DELETE FROM schemas WHERE catalog = ?1 AND name = ?2",
                [catalog, schema],
            )
            .map_err(db_err)?;
        Ok(())
    }

    /// Creates the Delta table, records it and returns the version it made.
    /// With `SaveMode::Overwrite` an existing table gets the new schema and
    /// loses its rows, but keeps its history.
    pub async fn create_table(
        &self,
        catalog: &str,
        schema: &str,
        table: &str,
        columns: &Schema,
        mode: SaveMode,
    ) -> Result<Option<Version>> {
        check_name(table)?;
        if !self.schema_exists(catalog, schema)? {
            return plan_err!("schema '{catalog}.{schema}' doesn't exist");
        }
        let columns: StructType = columns
            .try_into_kernel()
            .map_err(|e| DataFusionError::External(Box::new(e)))?;
        let created = CreateBuilder::new()
            .with_location(self.location(catalog, schema, table)?)
            .with_table_name(format!("{catalog}.{schema}.{table}"))
            .with_columns(columns.fields().cloned())
            .with_save_mode(mode)
            .await?;
        self.db()?
            .execute(
                "INSERT OR IGNORE INTO tables (catalog, schema, name) VALUES (?1, ?2, ?3)",
                [catalog, schema, table],
            )
            .map_err(db_err)?;
        Ok(created.version())
    }

    /// The table's current Delta version, or None if there's no such table.
    pub async fn version(
        &self,
        catalog: &str,
        schema: &str,
        table: &str,
    ) -> Result<Option<Version>> {
        if !self.table_exists(catalog, schema, table)? {
            return Ok(None);
        }
        Ok(self.delta_table(catalog, schema, table).await?.version())
    }

    /// Takes back a `create_table` whose rows failed to write. A new table is
    /// dropped, and a replaced one goes back to its `previous` version. If
    /// anyone has changed the table since `created`, it's left alone so their
    /// change isn't lost.
    pub async fn undo_create(
        &self,
        catalog: &str,
        schema: &str,
        table: &str,
        previous: Option<Version>,
        created: Option<Version>,
    ) -> Result<()> {
        let current = self.delta_table(catalog, schema, table).await?;
        if current.version() != created {
            return exec_err!(
                "'{catalog}.{schema}.{table}' changed in the meantime, so it was left as is"
            );
        }
        match previous {
            None => {
                self.drop_table(catalog, schema, table)?;
            }
            Some(version) => {
                current.restore().with_version_to_restore(version).await?;
            }
        }
        Ok(())
    }

    /// Deletes the table and its data. Returns false if there was no such table.
    pub fn drop_table(&self, catalog: &str, schema: &str, table: &str) -> Result<bool> {
        if !self.table_exists(catalog, schema, table)? {
            return Ok(false);
        }
        // The data goes first. If that fails, the table is still listed and
        // dropping it again can finish the job.
        remove_dir_if_present(&self.root.join(catalog).join(schema).join(table))?;
        self.db()?
            .execute(
                "DELETE FROM tables WHERE catalog = ?1 AND schema = ?2 AND name = ?3",
                [catalog, schema, table],
            )
            .map_err(db_err)?;
        Ok(true)
    }

    async fn open_table(
        &self,
        catalog: &str,
        schema: &str,
        table: &str,
    ) -> Result<Option<Arc<dyn TableProvider>>> {
        if !self.table_exists(catalog, schema, table)? {
            return Ok(None);
        }
        let table = self.delta_table(catalog, schema, table).await?;
        Ok(Some(table.table_provider().await?))
    }

    async fn delta_table(&self, catalog: &str, schema: &str, table: &str) -> Result<DeltaTable> {
        Ok(open_table(ensure_table_uri(self.location(catalog, schema, table)?)?).await?)
    }

    fn location(&self, catalog: &str, schema: &str, table: &str) -> Result<String> {
        let path = self.root.join(catalog).join(schema).join(table);
        match path.to_str() {
            Some(path) => Ok(path.to_owned()),
            None => exec_err!("the warehouse path {} isn't valid UTF-8", path.display()),
        }
    }

    fn db(&self) -> Result<MutexGuard<'_, Connection>> {
        self.db
            .lock()
            .map_err(|_| DataFusionError::Execution("the catalog database lock is poisoned".into()))
    }

    fn names(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<String>> {
        let db = self.db()?;
        let mut statement = db.prepare_cached(sql).map_err(db_err)?;
        let names = statement
            .query_map(params, |row| row.get(0))
            .and_then(|rows| rows.collect())
            .map_err(db_err)?;
        Ok(names)
    }

    fn exists(&self, sql: &str, params: impl rusqlite::Params) -> Result<bool> {
        let found: Option<i64> = self
            .db()?
            .query_row(sql, params, |row| row.get(0))
            .optional()
            .map_err(db_err)?;
        Ok(found.is_some())
    }
}

#[derive(Debug)]
pub struct Catalogs(pub Arc<Store>);

impl CatalogProviderList for Catalogs {
    fn register_catalog(
        &self,
        _name: String,
        _catalog: Arc<dyn CatalogProvider>,
    ) -> Option<Arc<dyn CatalogProvider>> {
        None
    }

    fn catalog_names(&self) -> Vec<String> {
        self.0.catalogs().unwrap_or_default()
    }

    fn catalog(&self, name: &str) -> Option<Arc<dyn CatalogProvider>> {
        self.0.catalog_exists(name).ok()?.then(|| {
            Arc::new(Catalog {
                store: self.0.clone(),
                name: name.to_owned(),
            }) as _
        })
    }
}

#[derive(Debug)]
struct Catalog {
    store: Arc<Store>,
    name: String,
}

impl CatalogProvider for Catalog {
    fn schema_names(&self) -> Vec<String> {
        self.store.schemas(&self.name).unwrap_or_default()
    }

    fn schema(&self, name: &str) -> Option<Arc<dyn SchemaProvider>> {
        self.store.schema_exists(&self.name, name).ok()?.then(|| {
            Arc::new(Database {
                store: self.store.clone(),
                catalog: self.name.clone(),
                name: name.to_owned(),
            }) as _
        })
    }
}

/// One schema. Named so it doesn't clash with Arrow's `Schema`.
#[derive(Debug)]
struct Database {
    store: Arc<Store>,
    catalog: String,
    name: String,
}

#[async_trait]
impl SchemaProvider for Database {
    fn table_names(&self) -> Vec<String> {
        self.store
            .tables(&self.catalog, &self.name)
            .unwrap_or_default()
    }

    async fn table(&self, name: &str) -> Result<Option<Arc<dyn TableProvider>>> {
        self.store.open_table(&self.catalog, &self.name, name).await
    }

    /// Every table here is a base table. Answering from the catalog keeps
    /// `information_schema.tables` from opening each Delta table.
    async fn table_type(&self, name: &str) -> Result<Option<TableType>> {
        let exists = self.store.table_exists(&self.catalog, &self.name, name)?;
        Ok(exists.then_some(TableType::Base))
    }

    fn table_exist(&self, name: &str) -> bool {
        self.store
            .table_exists(&self.catalog, &self.name, name)
            .unwrap_or(false)
    }
}

fn check_name(name: &str) -> Result<()> {
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        return plan_err!("'{name}' isn't a valid name. Use letters, digits and underscores.");
    }
    Ok(())
}

fn remove_dir_if_present(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}
