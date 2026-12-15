use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use datafusion::arrow::util::pretty::pretty_format_batches_with_schema;
use datafusion::common::{Result, plan_err};
use minibricks::engine::Engine;
use minibricks::tokens::Tokens;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,

    /// The directory that holds your catalogs and tables [default: the
    /// minibricks folder in your user data directory]
    #[arg(long, env = "MINIBRICKS_WAREHOUSE", global = true)]
    warehouse: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Command {
    /// Run SQL and print the results
    Sql {
        /// The SQL to run. Separate statements with semicolons. Tables you
        /// create live in the warehouse, and files can be read by their path:
        /// SELECT * FROM 'trips.parquet'
        query: String,
    },
    /// Serve the HTTP API
    Serve {
        /// The address to listen on. Use 0.0.0.0:8080 to accept connections
        /// from other machines.
        #[arg(long, default_value = "127.0.0.1:8080")]
        addr: SocketAddr,
    },
    /// Manage the tokens that sign in to the HTTP API
    #[command(subcommand)]
    Token(TokenCommand),
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Make a token and print it. It's shown only once.
    Create {
        /// A name to tell the token apart, like the machine that uses it
        name: String,
    },
    /// List tokens and when each was last used
    List,
    /// Delete a token so it stops working
    Revoke { name: String },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match warehouse(cli.warehouse) {
        Ok(warehouse) => run(cli.command, &warehouse).await,
        Err(e) => Err(e),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: Command, warehouse: &Path) -> Result<()> {
    match command {
        Command::Sql { query } => sql(&Engine::open(warehouse)?, &query).await,
        Command::Serve { addr } => {
            let engine = Engine::open(warehouse)?;
            let tokens = Tokens::open(warehouse)?;
            Ok(minibricks::server::serve(engine, tokens, addr).await?)
        }
        Command::Token(command) => token(&Tokens::open(warehouse)?, command),
    }
}

fn warehouse(warehouse: Option<PathBuf>) -> Result<PathBuf> {
    match warehouse.or_else(|| Some(dirs::data_dir()?.join("minibricks"))) {
        Some(path) => Ok(path),
        None => plan_err!("couldn't find a data directory. Pass --warehouse."),
    }
}

fn token(tokens: &Tokens, command: TokenCommand) -> Result<()> {
    match command {
        TokenCommand::Create { name } => {
            let token = tokens.create(&name)?;
            // The token goes to stdout on its own so scripts can capture it.
            println!("{token}");
            eprintln!("Save this token now. minibricks keeps only a hash of it.");
        }
        TokenCommand::List => {
            for token in tokens.list()? {
                let used = match token.last_used_at {
                    Some(at) => format!("{at} UTC"),
                    None => "never".into(),
                };
                println!(
                    "{}\tcreated {} UTC\tlast used {used}",
                    token.name, token.created_at
                );
            }
        }
        TokenCommand::Revoke { name } => {
            if !tokens.revoke(&name)? {
                return plan_err!("there's no token named '{name}'");
            }
        }
    }
    Ok(())
}

async fn sql(engine: &Engine, query: &str) -> Result<()> {
    for output in engine.run(query, None).await?.into_iter().flatten() {
        println!(
            "{}",
            pretty_format_batches_with_schema(output.schema, &output.batches)?
        );
    }
    Ok(())
}
