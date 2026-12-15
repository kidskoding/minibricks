use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use datafusion::arrow::datatypes::Schema;
use datafusion::catalog::{SchemaProvider, TableProvider};
use datafusion::common::{DataFusionError, Result, plan_err};
use deltalake::kernel::StructType;
use deltalake::kernel::engine::arrow_conversion::TryIntoKernel;
use deltalake::operations::create::CreateBuilder;
use deltalake::protocol::SaveMode;
use deltalake::{ensure_table_uri, open_table};

/// Delta tables kept under one directory, one subdirectory per table.
#[derive(Debug)]
pub struct Warehouse {
    root: PathBuf,
}

impl Warehouse {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub async fn create(&self, name: &str, schema: &Schema, mode: SaveMode) -> Result<()> {
        let location = self.location(name)?;
        let schema: StructType = schema
            .try_into_kernel()
            .map_err(|e| DataFusionError::External(Box::new(e)))?;
        CreateBuilder::new()
            .with_location(location)
            .with_table_name(name)
            .with_columns(schema.fields().cloned())
            .with_save_mode(mode)
            .await?;
        Ok(())
    }

    /// Deletes the table and its data. Returns false if there was no such table.
    pub fn drop(&self, name: &str) -> Result<bool> {
        if !self.table_exist(name) {
            return Ok(false);
        }
        fs::remove_dir_all(self.root.join(name))?;
        Ok(true)
    }

    fn location(&self, name: &str) -> Result<String> {
        if !is_valid_name(name) {
            return plan_err!(
                "'{name}' isn't a valid table name. Use letters, digits and underscores."
            );
        }
        let path = self.root.join(name);
        match path.to_str() {
            Some(path) => Ok(path.to_owned()),
            None => plan_err!("the warehouse path {} isn't valid UTF-8", path.display()),
        }
    }
}

#[async_trait]
impl SchemaProvider for Warehouse {
    fn table_names(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| self.table_exist(name))
            .collect();
        names.sort();
        names
    }

    async fn table(&self, name: &str) -> Result<Option<Arc<dyn TableProvider>>> {
        if !self.table_exist(name) {
            return Ok(None);
        }
        let table = open_table(ensure_table_uri(self.location(name)?)?).await?;
        Ok(Some(table.table_provider().await?))
    }

    fn table_exist(&self, name: &str) -> bool {
        is_valid_name(name) && self.root.join(name).join("_delta_log").is_dir()
    }
}

fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}
