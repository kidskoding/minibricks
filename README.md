# minibricks

Databricks but lightweight, self-hosted, and free.

minibricks is early. Right now it stores tables in Delta Lake format and runs SQL over them and over CSV, Parquet and JSON files. The goal for v1 is a single Rust binary that stores Delta Lake tables, runs SQL over them, runs scheduled jobs, and has a web UI, all on a laptop or a small server.

## Usage

Read a file by its path in the `FROM` clause:

```sh
minibricks sql "SELECT city, count(*) FROM 'trips.csv' GROUP BY city"
```

`COPY ... TO` writes results out, so the same command converts between formats:

```sh
minibricks sql "COPY (SELECT * FROM 'trips.csv') TO 'trips.parquet'"
```

### Tables

Tables are Delta Lake tables and they stay between runs:

```sh
minibricks sql "CREATE TABLE trips AS SELECT * FROM 'trips.csv'"
minibricks sql "INSERT INTO trips VALUES ('peoria', 9)"
minibricks sql "SELECT city, sum(miles) FROM trips GROUP BY city"
```

`CREATE TABLE` takes a column list or a query, and also `IF NOT EXISTS` and `OR REPLACE`. `DROP TABLE` deletes the table and its data. `UPDATE`, `DELETE` and `MERGE` aren't supported yet.

### Catalogs and schemas

Like Databricks, tables have three-part names: `catalog.schema.table`. A table named `trips` is `main.default.trips`, and `sales.orders` is `main.sales.orders`.

```sh
minibricks sql "CREATE SCHEMA sales; CREATE TABLE sales.orders (id BIGINT, total DOUBLE)"
minibricks sql "CREATE DATABASE lab; CREATE SCHEMA lab.raw"
minibricks sql "SHOW TABLES"
```

`CREATE DATABASE` makes a catalog. `DROP SCHEMA` only drops an empty schema unless you add `CASCADE`.

Everything lives in the warehouse directory: a `minibricks.db` SQLite file with the names, and one directory per table at `<catalog>/<schema>/<table>`. The warehouse is `minibricks` in your user data directory (`~/.local/share/minibricks` on Linux, `~/Library/Application Support/minibricks` on macOS). Pass `--warehouse` or set `MINIBRICKS_WAREHOUSE` to use another one.

## Development

The Rust toolchain is pinned to a nightly in `rust-toolchain.toml`.

With [devenv](https://devenv.sh), run:

```sh
devenv shell
```

That gives you the pinned nightly with rust-analyzer, the cargo tools listed in `devenv.nix`, and git hooks that run rustfmt, clippy and alejandra before each commit.

Without devenv, rustup reads `rust-toolchain.toml` and installs the same nightly the first time you run cargo:

```sh
cargo build
cargo test
```

## License

[MIT](LICENSE)
