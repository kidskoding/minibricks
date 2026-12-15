mod catalog;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use datafusion::arrow::datatypes::Schema;
use datafusion::common::{Result, SchemaReference, TableReference, not_impl_err, plan_err};
use datafusion::dataframe::DataFrameWriteOptions;
use datafusion::execution::SessionStateBuilder;
use datafusion::logical_expr::{
    CreateCatalog, CreateCatalogSchema, CreateMemoryTable, DdlStatement, DropCatalogSchema,
    DropTable, LogicalPlan,
};
use datafusion::prelude::{DataFrame, SessionConfig, SessionContext};
use datafusion::sql::parser::DFParser;
use deltalake::protocol::SaveMode;

use crate::catalog::{Catalogs, DEFAULT_CATALOG, DEFAULT_SCHEMA, Store};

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

        /// The directory that holds your catalogs and tables [default: the
        /// minibricks folder in your user data directory]
        #[arg(long, env = "MINIBRICKS_WAREHOUSE")]
        warehouse: Option<PathBuf>,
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

async fn sql(query: &str, warehouse: Option<PathBuf>) -> Result<()> {
    let warehouse = match warehouse.or_else(|| Some(dirs::data_dir()?.join("minibricks"))) {
        Some(path) => path,
        None => return plan_err!("couldn't find a data directory. Pass --warehouse."),
    };
    let store = Arc::new(Store::open(warehouse)?);
    let config = SessionConfig::new()
        .with_information_schema(true)
        .with_create_default_catalog_and_schema(false)
        .with_default_catalog_and_schema(DEFAULT_CATALOG, DEFAULT_SCHEMA);
    let state = SessionStateBuilder::new()
        .with_config(config)
        .with_default_features()
        .with_catalog_list(Arc::new(Catalogs(store.clone())))
        .build();
    let ctx = SessionContext::new_with_state(state).enable_url_table();

    for statement in DFParser::parse_sql(query)? {
        match ctx.state().statement_to_plan(statement).await? {
            LogicalPlan::Ddl(DdlStatement::CreateMemoryTable(create)) => {
                create_table(&ctx, &store, create).await?
            }
            LogicalPlan::Ddl(DdlStatement::DropTable(drop)) => drop_table(&store, drop)?,
            LogicalPlan::Ddl(DdlStatement::CreateCatalog(create)) => {
                create_catalog(&store, create)?
            }
            LogicalPlan::Ddl(DdlStatement::CreateCatalogSchema(create)) => {
                create_schema(&store, create)?
            }
            LogicalPlan::Ddl(DdlStatement::DropCatalogSchema(drop)) => drop_schema(&store, drop)?,
            plan => ctx.execute_logical_plan(plan).await?.show().await?,
        }
    }
    Ok(())
}

async fn create_table(
    ctx: &SessionContext,
    store: &Store,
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
    let name = name.resolve(DEFAULT_CATALOG, DEFAULT_SCHEMA);
    let (catalog, schema, table) = (&*name.catalog, &*name.schema, &*name.table);

    if store.table_exists(catalog, schema, table)? {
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
    let columns = input.schema().as_arrow();
    if has_rows {
        // Like Databricks, a table made from a query takes nulls in every
        // column, even one the query filled with a literal.
        store
            .create_table(catalog, schema, table, &nullable(columns), mode)
            .await?;
    } else {
        store
            .create_table(catalog, schema, table, columns, mode)
            .await?;
    }

    if has_rows {
        DataFrame::new(ctx.state(), input.as_ref().clone())
            .write_table(&name.to_string(), DataFrameWriteOptions::new())
            .await?;
    }
    Ok(())
}

fn drop_table(store: &Store, drop: DropTable) -> Result<()> {
    let name = drop.name.resolve(DEFAULT_CATALOG, DEFAULT_SCHEMA);
    if !store.drop_table(&name.catalog, &name.schema, &name.table)? && !drop.if_exists {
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

fn create_catalog(store: &Store, create: CreateCatalog) -> Result<()> {
    if create.if_not_exists && store.catalog_exists(&create.catalog_name)? {
        return Ok(());
    }
    store.create_catalog(&create.catalog_name)
}

fn create_schema(store: &Store, create: CreateCatalogSchema) -> Result<()> {
    let (catalog, schema) = match TableReference::from(create.schema_name.as_str()) {
        TableReference::Bare { table } => (DEFAULT_CATALOG.into(), table),
        TableReference::Partial { schema, table } => (schema, table),
        TableReference::Full { .. } => {
            return plan_err!(
                "'{}' has too many parts for a schema name",
                create.schema_name
            );
        }
    };
    if create.if_not_exists && store.schema_exists(&catalog, &schema)? {
        return Ok(());
    }
    store.create_schema(&catalog, &schema)
}

fn drop_schema(store: &Store, drop: DropCatalogSchema) -> Result<()> {
    let (catalog, schema) = match &drop.name {
        SchemaReference::Bare { schema } => (DEFAULT_CATALOG, &**schema),
        SchemaReference::Full { catalog, schema } => (&**catalog, &**schema),
    };
    if (catalog, schema) == (DEFAULT_CATALOG, DEFAULT_SCHEMA) {
        return plan_err!("the default schema '{catalog}.{schema}' can't be dropped");
    }
    if !store.schema_exists(catalog, schema)? {
        if drop.if_exists {
            return Ok(());
        }
        return plan_err!("schema '{catalog}.{schema}' doesn't exist");
    }
    store.drop_schema(catalog, schema, drop.cascade)
}
