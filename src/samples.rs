//! Small sample tables, so a new warehouse has something to query. They're
//! the same data the web UI's demo shows.

use std::fs;

use datafusion::common::{DataFusionError, Result};

use crate::engine::Engine;

const TABLES: [(&str, &str); 3] = [
    ("trips", include_str!("../demo/data/trips.csv")),
    ("customers", include_str!("../demo/data/customers.csv")),
    ("orders", include_str!("../demo/data/orders.csv")),
];

/// Creates `samples.trips`, `samples.customers` and `samples.orders`, and
/// leaves any of them that already exist as they are.
pub async fn add(engine: &Engine) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut sql = String::from("CREATE SCHEMA IF NOT EXISTS samples;");
    for (table, csv) in TABLES {
        let path = dir.path().join(format!("{table}.csv"));
        fs::write(&path, csv)?;
        let path = path
            .to_str()
            .ok_or_else(|| DataFusionError::Execution("the temporary path isn't UTF-8".into()))?
            .replace('\'', "''");
        sql.push_str(&format!(
            "CREATE TABLE IF NOT EXISTS samples.{table} AS SELECT * FROM '{path}';"
        ));
    }
    engine.run(&sql, None).await?;
    Ok(())
}
