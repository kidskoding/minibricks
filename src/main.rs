mod warehouse;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use datafusion::arrow::datatypes::Schema;
use datafusion::catalog::SchemaProvider;
use datafusion::common::{Result, TableReference, not_impl_err, plan_err};
use datafusion::dataframe::DataFrameWriteOptions;
use datafusion::logical_expr::{CreateMemoryTable, DdlStatement, DropTable, LogicalPlan};
use datafusion::prelude::{DataFrame, SessionConfig, SessionContext};
use datafusion::sql::parser::DFParser;
use deltalake::protocol::SaveMode;

use crate::warehouse::Warehouse;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run SQL and print the results
    Sql {
        /// The SQL to run. Separate statements with semicolons. Tables you
        /// create live in the warehouse, and files can be read by their path:
        /// SELECT * FROM 'trips.parquet'
        query: String,

        /// The directory that holds your tables
        #[arg(long, env = "MINIBRICKS_WAREHOUSE", default_value = "warehouse")]
        warehouse: PathBuf,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Sql { query, warehouse } => sql(&query, warehouse).await,
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn sql(query: &str, warehouse: PathBuf) -> Result<()> {
    let warehouse = Arc::new(Warehouse::new(warehouse));
    let ctx = SessionContext::new_with_config(SessionConfig::new().with_information_schema(true));
    ctx.catalog("datafusion")
        .expect("the default catalog exists")
        .register_schema("public", warehouse.clone())?;
    let ctx = ctx.enable_url_table();

    for statement in DFParser::parse_sql(query)? {
        match ctx.state().statement_to_plan(statement).await? {
            LogicalPlan::Ddl(DdlStatement::CreateMemoryTable(create)) => {
                create_table(&ctx, &warehouse, create).await?
            }
            LogicalPlan::Ddl(DdlStatement::DropTable(drop)) => drop_table(&warehouse, drop)?,
            plan => ctx.execute_logical_plan(plan).await?.show().await?,
        }
    }
    Ok(())
}

async fn create_table(
    ctx: &SessionContext,
    warehouse: &Warehouse,
    create: CreateMemoryTable,
) -> Result<()> {
    let CreateMemoryTable {
        name,
        constraints,
        input,
        if_not_exists,
        or_replace,
        column_defaults,
        ..
    } = create;

    if !constraints.is_empty() {
        return not_impl_err!("table constraints aren't supported");
    }
    if !column_defaults.is_empty() {
        return not_impl_err!("column defaults aren't supported");
    }
    let name = bare_name(&name)?;

    if warehouse.table_exist(name) {
        if if_not_exists {
            return Ok(());
        }
        if !or_replace {
            return plan_err!("table '{name}' already exists");
        }
    }
    let mode = if or_replace {
        SaveMode::Overwrite
    } else {
        SaveMode::ErrorIfExists
    };
    let has_rows = !matches!(
        input.as_ref(),
        LogicalPlan::EmptyRelation(empty) if !empty.produce_one_row
    );
    let schema = input.schema().as_arrow();
    if has_rows {
        // Like Databricks, a table made from a query takes nulls in every
        // column, even one the query filled with a literal.
        warehouse.create(name, &nullable(schema), mode).await?;
    } else {
        warehouse.create(name, schema, mode).await?;
    }

    if has_rows {
        DataFrame::new(ctx.state(), input.as_ref().clone())
            .write_table(name, DataFrameWriteOptions::new())
            .await?;
    }
    Ok(())
}

fn drop_table(warehouse: &Warehouse, drop: DropTable) -> Result<()> {
    let name = bare_name(&drop.name)?;
    if !warehouse.drop(name)? && !drop.if_exists {
        return plan_err!("table '{name}' doesn't exist");
    }
    Ok(())
}

fn nullable(schema: &Schema) -> Schema {
    Schema::new(
        schema
            .fields()
            .iter()
            .map(|field| field.as_ref().clone().with_nullable(true))
            .collect::<Vec<_>>(),
    )
}

fn bare_name(name: &TableReference) -> Result<&str> {
    match name {
        TableReference::Bare { table } => Ok(table),
        _ => not_impl_err!("tables can't be qualified with a schema yet: {name}"),
    }
}
