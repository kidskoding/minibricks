use std::process::ExitCode;

use clap::{Parser, Subcommand};
use datafusion::error::Result;
use datafusion::prelude::SessionContext;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a SQL query and print the result
    Sql {
        /// The query to run. Read a CSV, Parquet or JSON file by its path:
        /// SELECT * FROM 'trips.parquet'
        query: String,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Sql { query } => sql(&query).await,
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn sql(query: &str) -> Result<()> {
    let ctx = SessionContext::new().enable_url_table();
    ctx.sql(query).await?.show().await
}
