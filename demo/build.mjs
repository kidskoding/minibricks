// Builds the demo from a running minibricks server: copies the web UI into
// site/, adds demo.css to label it as a demo, and records the server's answers
// to the requests the UI makes into fixtures.json, which worker.js plays back.
//
// Usage: node demo/build.mjs http://127.0.0.1:8080 <token>

import { copyFile, mkdir, rm, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const [server, token] = process.argv.slice(2);
const here = dirname(fileURLToPath(import.meta.url));
const site = join(here, "site");

// The UI loads the table tree with this query, so it has to match the one in
// the UI's source. Whitespace doesn't matter.
const TREE = `
  SELECT catalog_name, schema_name FROM information_schema.schemata
  WHERE schema_name <> 'information_schema'
  ORDER BY catalog_name, schema_name;
  SELECT table_catalog, table_schema, table_name FROM information_schema.tables
  WHERE table_schema <> 'information_schema'
  ORDER BY table_catalog, table_schema, table_name`;

// The UI offers these as sample queries to try.
const EXAMPLES = [
  {
    title: "Trips and average fare by city",
    sql: "SELECT city, count(*) AS trips, round(avg(fare), 2) AS average_fare FROM rides.trips GROUP BY city ORDER BY trips DESC",
  },
  {
    title: "What each customer spent",
    sql: "SELECT c.name, count(*) AS orders, sum(o.total) AS spent FROM sales.orders o JOIN sales.customers c ON c.id = o.customer_id GROUP BY c.name ORDER BY spent DESC",
  },
];

const normalize = (sql) => sql.replace(/\s+/g, " ").trim().replace(/;$/, "");

async function api(method, path, body) {
  const response = await fetch(server + path, {
    method,
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    body: body && JSON.stringify(body),
  });
  if (!response.ok) {
    throw new Error(`${method} ${path} answered ${response.status}: ${await response.text()}`);
  }
  return response.json();
}

// Same quoting as the UI, so the recorded queries match what it sends.
const ident = (name) => (/^[a-z_][a-z0-9_]*$/.test(name) ? name : `"${name.replaceAll('"', '""')}"`);

async function record() {
  const sql = {};
  const run = async (query) => {
    sql[normalize(query)] = await api("POST", "/api/sql", { query });
    return sql[normalize(query)];
  };

  const [, tables] = (await run(TREE)).results;
  for (const parts of tables.rows) {
    const table = parts.map(ident).join(".");
    await run(`DESCRIBE ${table}`);
    await run(`SELECT * FROM ${table} LIMIT 100`);
  }
  for (const { sql: query } of EXAMPLES) {
    await run(query);
  }

  const get = {};
  const read = async (path) => (get[path] = await api("GET", path));
  const { jobs } = await read("/api/jobs");
  for (const { name } of jobs) {
    const path = `/api/jobs/${encodeURIComponent(name)}`;
    await read(path);
    for (const limit of ["", "?limit=10", "?limit=20"]) {
      await read(`${path}/runs${limit}`);
    }
  }
  return { sql, get };
}

// Cloudflare serves site/ itself, so the security headers the server puts on
// the UI go into a _headers file to keep the demo as locked down.
async function keepHeaders(headers) {
  const names = ["content-security-policy", "x-content-type-options"];
  const lines = names.map((name) => {
    const value = headers.get(name);
    if (!value) {
      throw new Error(`the server sent the UI without a ${name} header`);
    }
    return `  ${name}: ${value}`;
  });
  await mkdir(site, { recursive: true });
  await writeFile(join(site, "_headers"), ["/*", ...lines, ""].join("\n"));
}

// Fetches the UI's page and every file it refers to by an absolute path.
async function copyUi() {
  await rm(site, { recursive: true, force: true });
  const queue = ["/"];
  const seen = new Set(queue);
  while (queue.length > 0) {
    const path = queue.shift();
    const response = await fetch(server + path);
    if (!response.ok) {
      throw new Error(`GET ${path} answered ${response.status}`);
    }
    if (path === "/") {
      await keepHeaders(response.headers);
    }
    const bytes = Buffer.from(await response.arrayBuffer());
    const file = join(site, path === "/" ? "index.html" : path);
    await mkdir(dirname(file), { recursive: true });
    await writeFile(file, path === "/" ? labelDemo(bytes) : bytes);
    if (/\.(html|js|css)$/.test(file)) {
      for (const [, next] of bytes.toString().matchAll(/["'(](\/[\w./-]+\.(?:css|js|wasm|svg))["')]/g)) {
        if (!seen.has(next)) {
          seen.add(next);
          queue.push(next);
        }
      }
    }
  }
  await copyFile(join(here, "demo.css"), join(site, "demo.css"));
  return [...seen];
}

function labelDemo(page) {
  const html = page.toString();
  if (!html.includes("</head>")) {
    throw new Error("the UI's page has no </head> to add demo.css to");
  }
  // The meta tag tells the UI to offer an Enter demo button instead of
  // asking for a token. A JSON script isn't run, so the CSP allows it.
  const examples = JSON.stringify(EXAMPLES).replaceAll("<", "\\u003c");
  return Buffer.from(
    html.replace(
      "</head>",
      '<meta name="minibricks-demo">\n<link rel="stylesheet" href="/demo.css">\n' +
        `<script type="application/json" id="minibricks-examples">${examples}</script>\n</head>`,
    ),
  );
}

const files = await copyUi();
const fixtures = await record();
await writeFile(join(here, "fixtures.json"), JSON.stringify(fixtures));
console.log(`Copied ${files.join(", ")}`);
console.log(`Recorded ${Object.keys(fixtures.sql).length} queries and ${Object.keys(fixtures.get).length} reads`);
