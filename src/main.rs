use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use datafusion::arrow::util::pretty::pretty_format_batches_with_schema;
use datafusion::common::{Result, plan_err};
use minibricks::engine::Engine;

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
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match open(cli.warehouse) {
        Ok(engine) => match cli.command {
            Command::Sql { query } => sql(&engine, &query).await,
            Command::Serve { addr } => minibricks::server::serve(engine, addr)
                .await
                .map_err(Into::into),
        },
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

fn open(warehouse: Option<PathBuf>) -> Result<Engine> {
    match warehouse.or_else(|| Some(dirs::data_dir()?.join("minibricks"))) {
        Some(path) => Engine::open(path),
        None => plan_err!("couldn't find a data directory. Pass --warehouse."),
    }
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
