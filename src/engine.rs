use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;

use datafusion::arrow::datatypes::{DataType, Schema, SchemaRef, TimeUnit};
use datafusion::arrow::record_batch::RecordBatch;
use datafusion::common::{
    DataFusionError, Result, SchemaReference, TableReference, exec_err, not_impl_err, plan_err,
};
use datafusion::dataframe::DataFrameWriteOptions;
use datafusion::execution::SessionStateBuilder;
use datafusion::logical_expr::{
    CreateCatalog, CreateCatalogSchema, CreateMemoryTable, DdlStatement, DropCatalogSchema,
    DropTable, Expr, LogicalPlan, LogicalPlanBuilder, cast,
};
use datafusion::prelude::{DataFrame, SessionConfig, SessionContext};
use datafusion::sql::parser::{DFParser, Statement};
use datafusion::sql::sqlparser::ast::Statement as SqlStatement;
use deltalake::protocol::SaveMode;
use futures::TryStreamExt;
use tokio::sync::{Mutex, MutexGuard};

use crate::catalog::{Catalogs, DEFAULT_CATALOG, DEFAULT_SCHEMA, Store};

/// Runs SQL against the catalogs and tables in one warehouse.
pub struct Engine {
    store: Arc<Store>,
    ctx: SessionContext,
    /// Held by every statement that changes the warehouse, so a failed CREATE
    /// TABLE AS can take itself back without undoing another write, even one
    /// from another process.
    lock_file: PathBuf,
    /// Queues this process's writers for the lock file without tying up a
    /// thread each.
    writers: Mutex<()>,
}

/// What one statement returned. Statements that change the catalog return
/// nothing.
pub struct Output {
    pub schema: SchemaRef,
    pub batches: Vec<RecordBatch>,
    /// True when the rows were cut off at the row limit.
    pub truncated: bool,
}

impl Engine {
    pub fn open(warehouse: impl Into<PathBuf>) -> Result<Self> {
        let warehouse = warehouse.into();
        let lock_file = warehouse.join("minibricks.lock");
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
        Ok(Self {
            store,
            ctx,
            lock_file,
            writers: Mutex::default(),
        })
    }

    /// Runs each statement in `sql` in order and stops at the first error.
    /// Each query returns at most `max_rows` rows.
    pub async fn run(&self, sql: &str, max_rows: Option<usize>) -> Result<Vec<Option<Output>>> {
        let mut outputs = Vec::new();
        for statement in DFParser::parse_sql(sql)? {
            // A write plans under the lock, so it starts from the warehouse as
            // the last writer left it.
            let _writing = if writes(&statement) {
                Some(self.lock().await?)
            } else {
                None
            };
            let plan = self.ctx.state().statement_to_plan(statement).await?;
            let output = match plan {
                LogicalPlan::Ddl(DdlStatement::CreateMemoryTable(create)) => {
                    self.create_table(create).await?;
                    None
                }
                LogicalPlan::Ddl(DdlStatement::DropTable(drop)) => {
                    self.drop_table(drop)?;
                    None
                }
                LogicalPlan::Ddl(DdlStatement::CreateCatalog(create)) => {
                    self.create_catalog(create)?;
                    None
                }
                LogicalPlan::Ddl(DdlStatement::CreateCatalogSchema(create)) => {
                    self.create_schema(create)?;
                    None
                }
                LogicalPlan::Ddl(DdlStatement::DropCatalogSchema(drop)) => {
                    self.drop_schema(drop)?;
                    None
                }
                plan => Some(self.query(plan, max_rows).await?),
            };
            outputs.push(output);
        }
        Ok(outputs)
    }

    /// Waits for this process's earlier writers, then for any other process's.
    /// The OS lets go of the lock when the file closes, even if the holder
    /// crashes.
    async fn lock(&self) -> Result<(MutexGuard<'_, ()>, File)> {
        let queued = self.writers.lock().await;
        let path = self.lock_file.clone();
        let file = tokio::task::spawn_blocking(move || {
            let file = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(path)?;
            file.lock()?;
            Ok::<_, std::io::Error>(file)
        })
        .await
        .map_err(|e| DataFusionError::External(Box::new(e)))??;
        Ok((queued, file))
    }

    async fn query(&self, plan: LogicalPlan, max_rows: Option<usize>) -> Result<Output> {
        let df = self.ctx.execute_logical_plan(plan).await?;
        let schema = Arc::new(df.schema().as_arrow().clone());
        let mut stream = df.execute_stream().await?;
        let mut batches = Vec::new();
        let mut rows = 0;
        let mut truncated = false;
        while let Some(batch) = stream.try_next().await? {
            let room = max_rows.map_or(usize::MAX, |max| max - rows);
            if batch.num_rows() > room {
                truncated = true;
                batches.push(batch.slice(0, room));
                break;
            }
            rows += batch.num_rows();
            batches.push(batch);
        }
        Ok(Output {
            schema,
            batches,
            truncated,
        })
    }

    async fn create_table(&self, create: CreateMemoryTable) -> Result<()> {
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

        if self.store.table_exists(catalog, schema, table)? {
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
        let input = fit_delta(input.as_ref().clone())?;
        let columns = input.schema().as_arrow();
        let created = if has_rows {
            // Like Databricks, a table made from a query takes nulls in every
            // column, even one the query filled with a literal.
            self.store
                .create_table(catalog, schema, table, &nullable(columns), mode)
                .await?
        } else {
            self.store
                .create_table(catalog, schema, table, columns, mode)
                .await?
        };

        if has_rows {
            let written = DataFrame::new(self.ctx.state(), input)
                .write_table(&name.to_string(), DataFrameWriteOptions::new())
                .await;
            if let Err(e) = written {
                return match self
                    .store
                    .undo_create(catalog, schema, table, created)
                    .await
                {
                    Ok(()) => Err(e),
                    Err(undo) => exec_err!("{e}. Taking the table back failed too: {undo}"),
                };
            }
        }
        Ok(())
    }

    fn drop_table(&self, drop: DropTable) -> Result<()> {
        let name = drop.name.resolve(DEFAULT_CATALOG, DEFAULT_SCHEMA);
        if !self
            .store
            .drop_table(&name.catalog, &name.schema, &name.table)?
            && !drop.if_exists
        {
            return plan_err!("table '{name}' doesn't exist");
        }
        Ok(())
    }

    fn create_catalog(&self, create: CreateCatalog) -> Result<()> {
        if create.if_not_exists && self.store.catalog_exists(&create.catalog_name)? {
            return Ok(());
        }
        self.store.create_catalog(&create.catalog_name)
    }

    fn create_schema(&self, create: CreateCatalogSchema) -> Result<()> {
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
        if create.if_not_exists && self.store.schema_exists(&catalog, &schema)? {
            return Ok(());
        }
        self.store.create_schema(&catalog, &schema)
    }

    fn drop_schema(&self, drop: DropCatalogSchema) -> Result<()> {
        let (catalog, schema) = match &drop.name {
            SchemaReference::Bare { schema } => (DEFAULT_CATALOG, &**schema),
            SchemaReference::Full { catalog, schema } => (&**catalog, &**schema),
        };
        if (catalog, schema) == (DEFAULT_CATALOG, DEFAULT_SCHEMA) {
            return plan_err!("the default schema '{catalog}.{schema}' can't be dropped");
        }
        if !self.store.schema_exists(catalog, schema)? {
            if drop.if_exists {
                return Ok(());
            }
            return plan_err!("schema '{catalog}.{schema}' doesn't exist");
        }
        self.store.drop_schema(catalog, schema, drop.cascade)
    }
}

fn writes(statement: &Statement) -> bool {
    match statement {
        Statement::Statement(statement) => matches!(
            **statement,
            SqlStatement::Insert(_)
                | SqlStatement::Update(_)
                | SqlStatement::Delete(_)
                | SqlStatement::Merge(_)
                | SqlStatement::Truncate(_)
                | SqlStatement::CreateTable(_)
                | SqlStatement::CreateSchema { .. }
                | SqlStatement::CreateDatabase { .. }
                | SqlStatement::Drop { .. }
        ),
        Statement::Explain(explain) => explain.options.analyze && writes(&explain.statement),
        _ => false,
    }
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

/// Casts the columns Delta Lake has no type for into ones it has. CSV files
/// give whole-second timestamps, and Parquet files can hold unsigned integers.
fn fit_delta(plan: LogicalPlan) -> Result<LogicalPlan> {
    let schema = Arc::clone(plan.schema());
    let fitted: Vec<_> = schema
        .fields()
        .iter()
        .map(|f| delta_type(f.data_type()))
        .collect();
    if fitted.iter().all(Option::is_none) {
        return Ok(plan);
    }
    let columns = schema
        .columns()
        .into_iter()
        .zip(schema.fields())
        .zip(fitted)
        .map(|((column, field), fitted)| match fitted {
            Some(to) => cast(Expr::Column(column), to).alias(field.name()),
            None => Expr::Column(column),
        });
    LogicalPlanBuilder::from(plan).project(columns)?.build()
}

fn delta_type(data_type: &DataType) -> Option<DataType> {
    Some(match data_type {
        DataType::Timestamp(TimeUnit::Second, tz) => {
            DataType::Timestamp(TimeUnit::Microsecond, tz.clone())
        }
        DataType::UInt8 => DataType::Int16,
        DataType::UInt16 => DataType::Int32,
        DataType::UInt32 => DataType::Int64,
        DataType::UInt64 => DataType::Decimal128(20, 0),
        _ => return None,
    })
}
