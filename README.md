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

Tables are Delta Lake tables. Each one is a directory in the warehouse, which is `./warehouse` unless you pass `--warehouse` or set `MINIBRICKS_WAREHOUSE`. They stay there between runs:

```sh
minibricks sql "CREATE TABLE trips AS SELECT * FROM 'trips.csv'"
minibricks sql "INSERT INTO trips VALUES ('peoria', 9)"
minibricks sql "SELECT city, sum(miles) FROM trips GROUP BY city"
```

`CREATE TABLE` takes a column list or a query, and also `IF NOT EXISTS` and `OR REPLACE`. `DROP TABLE` deletes the table and its data. `UPDATE`, `DELETE` and `MERGE` aren't supported yet.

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
