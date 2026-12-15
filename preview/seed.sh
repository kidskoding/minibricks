#!/usr/bin/env bash
# Fills an empty warehouse with the sample tables and jobs the preview shows.
# Usage: preview/seed.sh path/to/minibricks
set -euo pipefail
mb=$1
data=$(cd "$(dirname "$0")/data" && pwd)

"$mb" sql "
  CREATE SCHEMA rides;
  CREATE TABLE rides.trips AS
    SELECT id, city, CAST(started_at AS TIMESTAMP) AS started_at, distance_km, fare
    FROM '$data/trips.csv';
  CREATE SCHEMA sales;
  CREATE TABLE sales.customers AS SELECT * FROM '$data/customers.csv';
  CREATE TABLE sales.orders AS SELECT * FROM '$data/orders.csv'"

"$mb" job create daily-revenue --schedule "0 2 * * *" \
  "CREATE OR REPLACE TABLE sales.daily_revenue AS
   SELECT placed AS day, count(*) AS orders, sum(total) AS revenue
   FROM sales.orders GROUP BY placed ORDER BY placed"
"$mb" job run daily-revenue

# fare_usd doesn't exist, so this run fails and the preview shows a failed run.
"$mb" job create fares-by-city --schedule "*/30 * * * *" \
  "CREATE OR REPLACE TABLE rides.fares_by_city AS
   SELECT city, avg(fare_usd) AS average_fare FROM rides.trips GROUP BY city"
"$mb" job run fares-by-city || true

"$mb" job create weekly-cleanup --schedule "0 3 * * 1" \
  "DROP TABLE IF EXISTS rides.fares_by_city"
"$mb" job pause weekly-cleanup
