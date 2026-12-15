use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use datafusion::arrow::util::pretty::pretty_format_batches_with_schema;
use datafusion::common::{Result, plan_err};
use minibricks::engine::Engine;
use minibricks::jobs::Jobs;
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
    /// Serve the web UI and the HTTP API, and open the UI in your browser
    Serve {
        /// The address to listen on. Use 0.0.0.0:8080 to accept connections
        /// from other machines. [default: 127.0.0.1:8080, or the next free
        /// port after it]
        #[arg(long)]
        addr: Option<SocketAddr>,
        /// Don't open a browser
        #[arg(long)]
        headless: bool,
    },
    /// Manage the tokens that sign in to the HTTP API
    #[command(subcommand)]
    Token(TokenCommand),
    /// Manage SQL jobs that run on a schedule while `minibricks serve` runs
    #[command(subcommand)]
    Job(JobCommand),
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

#[derive(Subcommand)]
enum JobCommand {
    /// Add a job
    Create {
        name: String,
        /// When to run, as a five-field cron schedule in UTC. "0 2 * * *"
        /// runs at 02:00 every day.
        #[arg(long)]
        schedule: String,
        /// The SQL to run. Separate statements with semicolons.
        sql: String,
    },
    /// List jobs
    List,
    /// Show a job's recent runs, newest first
    Runs {
        name: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Run a job now and wait for it to finish
    Run { name: String },
    /// Stop a job from running on its schedule
    Pause { name: String },
    /// Put a paused job back on its schedule
    Resume { name: String },
    /// Delete a job and its runs
    Delete { name: String },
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
        Command::Serve { addr, headless } => {
            let engine = Engine::open(warehouse)?;
            let tokens = Tokens::open(warehouse)?;
            let jobs = Jobs::open(warehouse)?;
            Ok(minibricks::server::serve(engine, tokens, jobs, addr, !headless).await?)
        }
        Command::Token(command) => token(&Tokens::open(warehouse)?, command),
        Command::Job(command) => job(warehouse, command).await,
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

async fn job(warehouse: &Path, command: JobCommand) -> Result<()> {
    let jobs = Arc::new(Jobs::open(warehouse)?);
    match command {
        JobCommand::Create {
            name,
            schedule,
            sql,
        } => jobs.create(&name, &schedule, &sql)?,
        JobCommand::List => {
            for job in jobs.list()? {
                let state = if job.paused { "paused" } else { "active" };
                println!("{}\t{}\t{state}", job.name, job.schedule);
            }
        }
        JobCommand::Runs { name, limit } => {
            if jobs.get(&name)?.is_none() {
                return no_job(&name);
            }
            for run in jobs.runs(&name, limit)? {
                let finished = match run.finished_at {
                    Some(at) => format!("finished {at} UTC"),
                    None => "not finished".into(),
                };
                let error = run.error.unwrap_or_default().replace('\n', " ");
                println!(
                    "{}\t{}\tstarted {} UTC\t{finished}\t{error}",
                    run.id,
                    run.status.as_str(),
                    run.started_at
                );
            }
        }
        JobCommand::Run { name } => {
            let Some(job) = jobs.get(&name)? else {
                return no_job(&name);
            };
            // Nothing else in this process runs jobs, so the claim succeeds.
            if let Some(claim) = jobs.claim(job) {
                claim.run(&Engine::open(warehouse)?).await?;
            }
        }
        JobCommand::Pause { name } => {
            if !jobs.set_paused(&name, true)? {
                return no_job(&name);
            }
        }
        JobCommand::Resume { name } => {
            if !jobs.set_paused(&name, false)? {
                return no_job(&name);
            }
        }
        JobCommand::Delete { name } => {
            if !jobs.delete(&name)? {
                return no_job(&name);
            }
        }
    }
    Ok(())
}

fn no_job(name: &str) -> Result<()> {
    plan_err!("there's no job named '{name}'")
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
