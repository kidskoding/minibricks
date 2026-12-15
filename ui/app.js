const TOKEN_KEY = "minibricks.token";
const QUERY_KEY = "minibricks.query";
const NUMERIC_TYPE = /^(U?Int\d+|Float\d+|Decimal)/;

const $ = (id) => document.getElementById(id);
const isMac = /Mac|iPhone|iPad/.test(navigator.platform);

class Unauthorized extends Error {}

async function runSql(query) {
  let response;
  try {
    response = await fetch("/api/sql", {
      method: "POST",
      headers: {
        authorization: `Bearer ${localStorage.getItem(TOKEN_KEY)}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({ query }),
    });
  } catch {
    throw new Error("Couldn't reach the minibricks server.");
  }
  if (response.status === 401) throw new Unauthorized();
  const body = await response.json().catch(() => null);
  if (!response.ok) {
    throw new Error(body?.error ?? `The server answered ${response.status}.`);
  }
  return body.results;
}

function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  Object.assign(node, props);
  node.append(...children.filter((child) => child != null));
  return node;
}

function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "icon");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
  use.setAttribute("href", `#i-${name}`);
  svg.append(use);
  return svg;
}

// Names are lowercased unless quoted, so quote any name that isn't already
// lowercase.
function ident(name) {
  return /^[a-z_][a-z0-9_]*$/.test(name) ? name : `"${name.replaceAll('"', '""')}"`;
}

function qualified(...parts) {
  return parts.map(ident).join(".");
}

function plural(n, word) {
  return `${n.toLocaleString()} ${word}${n === 1 ? "" : "s"}`;
}

// Sign in

function showSignIn(message = "") {
  $("app").hidden = true;
  $("sign-in").hidden = false;
  $("sign-in-error").textContent = message;
  $("token").setAttribute("aria-invalid", String(Boolean(message)));
  $("token").focus();
}

function showApp() {
  $("sign-in").hidden = true;
  $("app").hidden = false;
  $("query").focus();
}

function signOut(message) {
  localStorage.removeItem(TOKEN_KEY);
  $("token").value = "";
  showSignIn(message);
}

$("sign-in-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const token = $("token").value.trim();
  if (!token) {
    showSignIn("Paste a token to sign in.");
    return;
  }
  localStorage.setItem(TOKEN_KEY, token);
  const button = event.currentTarget.querySelector("button");
  button.disabled = true;
  try {
    await loadTree();
    showApp();
  } catch (error) {
    localStorage.removeItem(TOKEN_KEY);
    showSignIn(error instanceof Unauthorized ? "That token isn't valid." : error.message);
  } finally {
    button.disabled = false;
  }
});

$("sign-out").addEventListener("click", () => signOut());

// Table tree

const TREE_QUERY = `
  SELECT catalog_name, schema_name FROM information_schema.schemata
  WHERE schema_name <> 'information_schema'
  ORDER BY catalog_name, schema_name;
  SELECT table_catalog, table_schema, table_name FROM information_schema.tables
  WHERE table_schema <> 'information_schema'
  ORDER BY table_catalog, table_schema, table_name`;

async function loadTree() {
  const refresh = $("refresh");
  refresh.setAttribute("aria-busy", "true");
  try {
    const [schemas, tables] = await runSql(TREE_QUERY);
    renderTree(schemas.rows, tables.rows);
  } finally {
    refresh.removeAttribute("aria-busy");
  }
}

function renderTree(schemaRows, tableRows) {
  const open = new Set(
    [...$("tree").querySelectorAll("details[open]")].map((node) => node.dataset.key),
  );
  const catalogs = new Map();
  for (const [catalog, schema] of schemaRows) {
    if (!catalogs.has(catalog)) catalogs.set(catalog, new Map());
    catalogs.get(catalog).set(schema, []);
  }
  for (const [catalog, schema, table] of tableRows) {
    catalogs.get(catalog)?.get(schema)?.push(table);
  }

  const nodes = [];
  for (const [catalog, schemas] of catalogs) {
    const schemaNodes = [];
    for (const [schema, tables] of schemas) {
      const tableNodes = tables.length
        ? tables.map((table) => tableNode(catalog, schema, table, open))
        : [el("p", { className: "note", textContent: "No tables" })];
      schemaNodes.push(branch(`${catalog}.${schema}`, schema, "schema", tableNodes, open));
    }
    nodes.push(branch(catalog, catalog, "catalog", schemaNodes, open));
  }
  $("tree").replaceChildren(...nodes);
}

function branch(key, name, kind, children, open) {
  const details = el(
    "details",
    {},
    el("summary", { className: "tree-row" }, icon(kind), el("span", { className: "name", textContent: name })),
    el("div", { className: "tree-children" }, ...children),
  );
  details.dataset.key = key;
  // Start with the default catalog and schema open so new tables show up.
  details.open = open.size ? open.has(key) : key === "main" || key === "main.default";
  return details;
}

function tableNode(catalog, schema, table, open) {
  const key = `${catalog}.${schema}.${table}`;
  const columns = el("ul", { className: "columns" });
  const summary = el(
    "summary",
    { className: "tree-row", title: "Show columns" },
    icon("table"),
    el("span", { className: "name", textContent: table }),
  );
  const details = el("details", {}, summary, columns);
  details.dataset.key = key;
  details.addEventListener("toggle", () => {
    if (details.open && !columns.childElementCount) loadColumns(columns, catalog, schema, table);
  });
  const preview_ = el(
    "button",
    { className: "tree-row leaf preview", type: "button" },
    el("span", { className: "name", textContent: "Preview rows" }),
  );
  preview_.addEventListener("click", () => preview(catalog, schema, table));
  columns.after(preview_);
  details.open = open.has(key);
  return details;
}

async function loadColumns(list, catalog, schema, table) {
  list.replaceChildren(el("li", { className: "note", textContent: "Loading…" }));
  try {
    const [description] = await runSql(`DESCRIBE ${qualified(catalog, schema, table)}`);
    list.replaceChildren(
      ...description.rows.map(([name, type]) =>
        el(
          "li",
          {},
          el("span", { textContent: name }),
          el("span", { className: "type", textContent: type, title: type }),
        ),
      ),
    );
  } catch (error) {
    if (error instanceof Unauthorized) return signOut("Your token stopped working. Sign in again.");
    list.replaceChildren(el("li", { className: "note error", textContent: error.message }));
  }
}

function preview(catalog, schema, table) {
  $("query").value = `SELECT * FROM ${qualified(catalog, schema, table)} LIMIT 100`;
  saveQuery();
  run();
}

$("refresh").addEventListener("click", () =>
  loadTree().catch((error) => {
    if (error instanceof Unauthorized) return signOut("Your token stopped working. Sign in again.");
    $("tree").replaceChildren(el("p", { className: "note error", textContent: error.message }));
  }),
);

// Running queries

let running = false;

function selectedQuery() {
  const editor = $("query");
  const { selectionStart, selectionEnd, value } = editor;
  const selected = value.slice(selectionStart, selectionEnd);
  return selected.trim() ? selected : value;
}

async function run() {
  const query = selectedQuery();
  if (running || !query.trim()) return;
  running = true;
  $("run").disabled = true;
  $("result-body").setAttribute("aria-busy", "true");
  $("result-meta").textContent = "Running…";
  const started = performance.now();
  try {
    const results = await runSql(query);
    showResults(results, performance.now() - started);
    // CREATE and DROP come back as null, so a null means the tree may be stale.
    if (results.includes(null)) loadTree().catch(() => {});
  } catch (error) {
    if (error instanceof Unauthorized) return signOut("Your token stopped working. Sign in again.");
    showError(error.message);
  } finally {
    running = false;
    $("run").disabled = false;
    $("result-body").removeAttribute("aria-busy");
  }
}

function showResults(results, elapsed) {
  const shown = results
    .map((result, index) => ({ result, index }))
    .filter(({ result }) => result);
  const tabs = $("result-tabs");
  const time = `${(elapsed / 1000).toFixed(2)} s`;

  if (!shown.length) {
    tabs.hidden = true;
    $("result-meta").textContent = time;
    const done = results.length === 1 ? "Done." : `Ran ${plural(results.length, "statement")}.`;
    $("result-body").replaceChildren(el("p", { className: "empty", textContent: `${done} Nothing to show.` }));
    return;
  }

  const select = (position) => {
    tabs.querySelectorAll(".tab").forEach((tab, i) => tab.setAttribute("aria-pressed", String(i === position)));
    showResultSet(shown[position].result, time);
  };
  tabs.hidden = shown.length < 2;
  tabs.replaceChildren(
    ...shown.map(({ index }, position) => {
      const tab = el("button", { className: "tab", type: "button", textContent: `Statement ${index + 1}` });
      tab.addEventListener("click", () => select(position));
      return tab;
    }),
  );
  select(shown.length - 1);
}

function showResultSet({ columns, rows, truncated }, time) {
  const meta = [el("span", { textContent: plural(rows.length, "row") }), el("span", { textContent: time })];
  if (truncated) {
    meta.push(el("span", { className: "warning", textContent: "Only the first rows are shown. Add a LIMIT to see a specific slice." }));
  }
  $("result-meta").replaceChildren(...meta);

  const numeric = columns.map(({ type }) => NUMERIC_TYPE.test(type));
  const head = el(
    "tr",
    {},
    ...columns.map(({ name, type }, i) =>
      el("th", { className: numeric[i] ? "number" : "", scope: "col" }, name, el("span", { className: "type", textContent: type })),
    ),
  );
  const body = document.createDocumentFragment();
  for (const row of rows) {
    const tr = document.createElement("tr");
    row.forEach((value, i) => tr.append(cell(value, numeric[i])));
    body.append(tr);
  }
  const table = el("table", { className: "grid" }, el("thead", {}, head), el("tbody", {}, body));
  const nodes = [table];
  if (!rows.length) nodes.push(el("p", { className: "empty", textContent: "The query returned no rows." }));
  $("result-body").replaceChildren(...nodes);
  $("result-body").scrollTop = 0;
}

function cell(value, numeric) {
  if (value === null) return el("td", { className: "null", textContent: "null" });
  const text = typeof value === "object" ? JSON.stringify(value) : String(value);
  return el("td", { className: numeric ? "number" : "", textContent: text, title: text.length > 40 ? text : "" });
}

function showError(message) {
  $("result-tabs").hidden = true;
  $("result-meta").textContent = "";
  const panel = el("div", { className: "error-panel" }, el("strong", { textContent: "The query failed" }), el("pre", { textContent: message }));
  panel.setAttribute("role", "alert");
  $("result-body").replaceChildren(panel);
}

// Editor

function saveQuery() {
  localStorage.setItem(QUERY_KEY, $("query").value);
}

$("query").addEventListener("input", saveQuery);
$("query").addEventListener("keydown", (event) => {
  if (event.key === "Enter" && (isMac ? event.metaKey : event.ctrlKey)) {
    event.preventDefault();
    run();
  }
});
$("run").addEventListener("click", run);

// Start

$("mod-key").textContent = isMac ? "⌘" : "Ctrl";
$("query").value = localStorage.getItem(QUERY_KEY) ?? "";

if (localStorage.getItem(TOKEN_KEY)) {
  loadTree()
    .then(showApp)
    .catch((error) => {
      if (error instanceof Unauthorized) signOut("Your token stopped working. Sign in again.");
      else {
        showApp();
        $("tree").replaceChildren(el("p", { className: "note error", textContent: error.message }));
      }
    });
} else {
  showSignIn();
}
