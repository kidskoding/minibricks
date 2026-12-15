# minibricks

Databricks but lightweight, self-hosted, and free.

minibricks is one Rust binary. It stores tables in Delta Lake format, runs SQL over them and over CSV, Parquet and JSON files, runs SQL jobs on a schedule, and serves a web UI. A laptop or a small server is enough to run it. It's early, so expect rough edges.

## Quickstart

```sh
curl -fsSL https://raw.githubusercontent.com/kidskoding/minibricks/master/install.sh | sh
minibricks serve
```

It opens minibricks in your browser, already signed in. While the warehouse is empty, the results pane offers three small sample tables, so your first query is one click away. If no browser opens, as over SSH, open the link it prints. Your tables live in your user data directory, so they're still there the next time you start it.

The script installs the latest release to `~/.local/bin`, or to `MINIBRICKS_INSTALL_DIR` if you set it, after checking its SHA-256 checksum. If that directory isn't on your `PATH`, which is common on macOS, `minibricks` won't be found as a command. The script tells you so and prints the full path to run instead. There are builds for Linux on x86_64 and arm64, and for macOS on Apple silicon. The Linux builds need glibc 2.28 or newer, which covers Debian 10, Ubuntu 20.04, RHEL 8 and anything later.

To install by hand, download the archive for your machine from the [releases page](https://github.com/kidskoding/minibricks/releases) and unpack it with `tar -xzf`. macOS blocks unsigned binaries downloaded in a browser, so if it refuses to open minibricks, run `xattr -d com.apple.quarantine minibricks` once.

You can also run it with [Docker](#docker), or build it yourself (see [Development](#development)).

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

Everything lives in the warehouse directory: a `minibricks.db` SQLite file with the names, a `minibricks.lock` file that writes take turns on, and one directory per table at `<catalog>/<schema>/<table>`. The warehouse is `minibricks` in your user data directory (`~/.local/share/minibricks` on Linux, `~/Library/Application Support/minibricks` on macOS). Pass `--warehouse` or set `MINIBRICKS_WAREHOUSE` to use another one.

### Server

`minibricks serve` runs the same SQL over HTTP. It listens on `127.0.0.1:8080`, or the next free port if something else has 8080, unless you pass `--addr`. Pass `--headless` to keep it from opening a browser.

Each time it starts, it prints a link to the web UI with a token in it. That token works until the server stops. For scripts and other machines, make an API token that lasts, then send it as a bearer token:

```sh
TOKEN=$(minibricks token create laptop)
minibricks serve --addr 127.0.0.1:8080 --headless &
curl -X POST localhost:8080/api/sql \
  -H "authorization: Bearer $TOKEN" \
  -H 'content-type: application/json' \
  -d '{"query": "SELECT city, count(*) AS trips FROM trips GROUP BY city ORDER BY city"}'
```

The response has one entry per statement, with the columns, the rows as arrays, and whether the rows were cut off. Decimals come back as strings so they keep every digit. A query sends back at most 10,000 rows. Statements that don't return rows, like `CREATE TABLE`, come back as `null`:

```json
{
  "results": [
    {
      "columns": [{ "name": "city", "type": "Utf8View" }, { "name": "trips", "type": "Int64" }],
      "rows": [["chicago", 2], ["urbana", 1]],
      "truncated": false
    }
  ]
}
```

The token is printed once. minibricks stores only a hash of it, so if you lose it, revoke it and make a new one. `minibricks token list` shows each token and when it was last used, and `minibricks token revoke laptop` turns one off. `/api/health` is the only API route that works without a token.

`POST /api/samples` adds the sample tables the web UI offers in an empty warehouse: `samples.trips`, `samples.customers` and `samples.orders`. Tables that already exist are left alone.

The server speaks plain HTTP. If it has to be reachable from other machines, put it behind a reverse proxy that handles TLS, so tokens aren't sent in the clear.

### Web UI

The server also hosts a small web UI at the same address. Open the link `minibricks serve` prints, or go to http://localhost:8080 and sign in with an API token. Browse catalogs, schemas and tables in the sidebar, and write SQL in the editor. <kbd>Ctrl</kbd>+<kbd>Enter</kbd> (<kbd>⌘</kbd>+<kbd>Enter</kbd> on a Mac) runs the query, or just the part you've selected. When you run several statements, each one that returns rows gets its own tab.

The Jobs page lists your scheduled jobs with when each runs next and how its last run went. From there you can create a job, run it now, pause it, delete it, or open its recent runs to see why one failed.

The UI is written in Rust with [Leptos](https://leptos.dev) and compiled to WebAssembly when you build minibricks, then bundled into the binary. There's no Node build and nothing else to deploy.

### Scheduled jobs

A job is SQL that runs on a cron schedule, like a nightly rollup:

```sh
minibricks job create daily-sales --schedule "0 2 * * *" \
  "INSERT INTO sales_by_day SELECT date_trunc('day', at), sum(amount) FROM sales GROUP BY 1"
```

Jobs run while `minibricks serve` is running, and a job added from the command line is picked up within a few seconds. Schedules use the five cron fields (minute, hour, day of month, month, day of week) and are read in UTC. If the server was down when a run was due, that run is skipped rather than made up later. A run that's still going when the job comes due again isn't started twice.

```sh
minibricks job list               # name, schedule, active or paused
minibricks job run daily-sales    # run it now and wait
minibricks job runs daily-sales   # recent runs, newest first, with any error
minibricks job pause daily-sales  # and resume
minibricks job delete daily-sales
```

The same things work over HTTP with a token:

| Request | Does |
| --- | --- |
| `GET /api/jobs` | Lists jobs with their next run time and last run |
| `POST /api/jobs` | Adds a job from `{"name", "schedule", "sql"}` |
| `GET /api/jobs/{name}` | Shows one job |
| `PATCH /api/jobs/{name}` | Pauses or resumes it with `{"paused": true}` or `false` |
| `DELETE /api/jobs/{name}` | Deletes it and its runs |
| `GET /api/jobs/{name}/runs` | Lists recent runs, newest first. `?limit=` goes up to 100 |
| `POST /api/jobs/{name}/runs` | Starts a run now and answers `202` with the run while it's still `running` |

Times are in UTC, like `2026-01-01T02:00:00Z`. Starting a run while the job is already running in the server answers `409`.

The last 100 runs of each job are kept. A job's statements run in order and it stops at the first error, which is saved with the run. Rows a `SELECT` returns aren't kept, so a job is for statements that write, like `INSERT`, `CREATE TABLE ... AS` and `COPY ... TO`.

## Docker

The image runs `minibricks serve` and keeps the warehouse in `/data`, so put a volume there:

```sh
docker run -d --name minibricks -p 8080:8080 -v minibricks:/data ghcr.io/kidskoding/minibricks
docker logs minibricks
```

Open the link in the logs to sign in. It changes when the container restarts, so check the logs again after one, or make a token that lasts with `docker exec minibricks minibricks token create laptop`. Every other command works through `docker exec` the same way, like `docker exec minibricks minibricks job list`.

The image is about 65 MB to download. It has no shell, just the binary and the C libraries it links, and it runs as a non-root user.

The published image is built for x86_64 and arm64, so it runs natively on Apple silicon and 64-bit Raspberry Pis. To build it yourself, run `docker build -t minibricks .` and use `minibricks` in place of the image name.

## Development

The Rust toolchain is pinned to a nightly in `rust-toolchain.toml`.

With [devenv](https://devenv.sh), run:

```sh
devenv shell
```

That gives you the pinned nightly with rust-analyzer, the cargo tools listed in `devenv.nix`, and git hooks that run rustfmt, clippy, alejandra and shellcheck before each commit.

Without devenv, rustup reads `rust-toolchain.toml` and installs the same nightly the first time you run cargo:

```sh
cargo build
cargo test
```

## License

[MIT](LICENSE)
