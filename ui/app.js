const TOKEN_KEY = "minibricks.token";
const QUERY_KEY = "minibricks.query";
const NUMERIC_TYPE = /^(U?Int\d+|Float\d+|Decimal)/;

const $ = (id) => document.getElementById(id);
const isMac = /Mac|iPhone|iPad/.test(navigator.platform);

class Unauthorized extends Error {}

async function api(method, path, body) {
  let response;
  try {
    response = await fetch(path, {
      method,
      headers: {
        authorization: `Bearer ${localStorage.getItem(TOKEN_KEY)}`,
        "content-type": "application/json",
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new Error("Couldn't reach the minibricks server.");
  }
  if (response.status === 401) throw new Unauthorized();
  const answer = await response.json().catch(() => null);
  if (!response.ok) {
    throw new Error(answer?.error ?? `The server answered ${response.status}.`);
  }
  return answer;
}

async function runSql(query) {
  return (await api("POST", "/api/sql", { query })).results;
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
  showView();
}

function signOut(message) {
  localStorage.removeItem(TOKEN_KEY);
  $("token").value = "";
  showSignIn(message);
}

// Signs out when the token stopped working, and says whether it did.
function signedOut(error) {
  if (error instanceof Unauthorized) {
    signOut("Your token stopped working. Sign in again.");
    return true;
  }
  return false;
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
    if (signedOut(error)) return;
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
    if (signedOut(error)) return;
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
    if (signedOut(error)) return;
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

// Views

function showView() {
  const view = location.hash === "#jobs" ? "jobs" : "query";
  $("query-view").hidden = view !== "query";
  $("jobs-view").hidden = view !== "jobs";
  for (const link of document.querySelectorAll(".view-link")) {
    if (link.dataset.view === view) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  if (view === "jobs") loadJobs();
  else {
    stopPolling();
    $("query").focus();
  }
}

window.addEventListener("hashchange", showView);

// Jobs

const relativeTime = new Intl.RelativeTimeFormat(undefined, { numeric: "auto" });
const dateTime = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

let jobs = [];
let selectedJob = null;
let pollTimer = null;

function timeNode(iso) {
  const date = new Date(iso);
  return el("time", { dateTime: iso, title: dateTime.format(date), textContent: relative(date) });
}

function relative(date) {
  const seconds = (date - Date.now()) / 1000;
  const size = Math.abs(seconds);
  if (size < 45) return seconds < 0 ? "just now" : "in a few seconds";
  if (size < 45 * 60) return relativeTime.format(Math.round(seconds / 60), "minute");
  if (size < 22 * 3600) return relativeTime.format(Math.round(seconds / 3600), "hour");
  return relativeTime.format(Math.round(seconds / 86400), "day");
}

function duration(run) {
  if (!run.finished_at) return "";
  const seconds = Math.round((new Date(run.finished_at) - new Date(run.started_at)) / 1000);
  if (seconds < 1) return "under a second";
  if (seconds < 120) return plural(seconds, "second");
  return plural(Math.round(seconds / 60), "minute");
}

function statusNode(run) {
  const labels = { running: "Running", succeeded: "Succeeded", failed: "Failed" };
  return el("span", { className: `status ${run.status}`, textContent: labels[run.status] });
}

async function loadJobs() {
  try {
    jobs = (await api("GET", "/api/jobs")).jobs;
    if (selectedJob && !jobs.some((job) => job.name === selectedJob)) selectedJob = null;
    renderJobs();
    if (selectedJob) await loadJobDetail();
    else $("job-detail").hidden = true;
  } catch (error) {
    if (signedOut(error)) return;
    $("jobs-list").replaceChildren(el("p", { className: "note error", textContent: error.message }));
  }
  schedulePoll();
}

// Poll while a run is going so its result shows up without a reload.
function schedulePoll() {
  stopPolling();
  if (!$("jobs-view").hidden && jobs.some((job) => job.last_run?.status === "running")) {
    pollTimer = setTimeout(loadJobs, 2000);
  }
}

function stopPolling() {
  clearTimeout(pollTimer);
  pollTimer = null;
}

function renderJobs() {
  if (!jobs.length) {
    $("jobs-list").replaceChildren(
      el(
        "div",
        { className: "jobs-empty" },
        el("p", { textContent: "No jobs yet." }),
        el("p", {
          className: "note",
          textContent: "A job runs SQL on a schedule, like an INSERT that adds up yesterday's orders every night.",
        }),
      ),
    );
    return;
  }

  const head = el(
    "tr",
    {},
    ...["Name", "Schedule", "Next run", "Last run"].map((label) => el("th", { scope: "col", textContent: label })),
  );
  const rows = jobs.map((job) => {
    // The whole row opens the job. The button is there for the keyboard, and
    // its click bubbles up to the row.
    const row = el(
      "tr",
      {},
      el("td", {}, el("button", { className: "job-name", type: "button", textContent: job.name })),
      el("td", {}, el("code", { textContent: job.schedule })),
      el("td", {}, job.paused ? el("span", { className: "badge", textContent: "Paused" }) : timeNode(job.next_run_at)),
      el("td", {}, ...(job.last_run ? [statusNode(job.last_run), " ", timeNode(job.last_run.started_at)] : [el("span", { className: "muted", textContent: "Never" })])),
    );
    row.addEventListener("click", () => selectJob(job.name));
    if (job.name === selectedJob) row.setAttribute("aria-selected", "true");
    return row;
  });
  $("jobs-list").replaceChildren(el("table", { className: "grid jobs-table" }, el("thead", {}, head), el("tbody", {}, ...rows)));
}

async function selectJob(name) {
  selectedJob = name;
  closeJobForm();
  renderJobs();
  await loadJobDetail();
  $("job-detail").scrollIntoView({ block: "nearest", behavior: "smooth" });
}

async function loadJobDetail() {
  const job = jobs.find((job) => job.name === selectedJob);
  if (!job) return;
  let runs;
  try {
    runs = (await api("GET", `/api/jobs/${encodeURIComponent(job.name)}/runs`)).runs;
  } catch (error) {
    if (signedOut(error)) return;
    $("job-detail").replaceChildren(el("p", { className: "note error", textContent: error.message }));
    $("job-detail").hidden = false;
    return;
  }

  const runNow = el("button", { className: "button primary", type: "button" }, icon("play"), "Run now");
  runNow.disabled = job.last_run?.status === "running";
  runNow.addEventListener("click", () => jobAction(() => api("POST", `/api/jobs/${encodeURIComponent(job.name)}/runs`)));
  const pause = el("button", { className: "button", type: "button" }, icon(job.paused ? "play" : "pause"), job.paused ? "Resume" : "Pause");
  pause.addEventListener("click", () =>
    jobAction(() => api("PATCH", `/api/jobs/${encodeURIComponent(job.name)}`, { paused: !job.paused })),
  );
  const remove = el("button", { className: "button danger", type: "button" }, icon("trash"), "Delete");
  remove.addEventListener("click", () => {
    if (!confirm(`Delete the job ${job.name} and its run history?`)) return;
    jobAction(async () => {
      await api("DELETE", `/api/jobs/${encodeURIComponent(job.name)}`);
      selectedJob = null;
    });
  });

  const facts = el(
    "dl",
    { className: "facts" },
    el("dt", { textContent: "Schedule" }),
    el("dd", {}, el("code", { textContent: job.schedule }), el("span", { className: "muted", textContent: " UTC" })),
    el("dt", { textContent: "Next run" }),
    el("dd", {}, job.paused ? "Paused" : timeNode(job.next_run_at)),
    el("dt", { textContent: "Created" }),
    el("dd", {}, timeNode(job.created_at)),
  );

  $("job-detail").replaceChildren(
    el(
      "header",
      { className: "detail-header" },
      el("h2", { textContent: job.name }),
      el("div", { className: "detail-actions" }, runNow, pause, remove),
    ),
    facts,
    el("pre", { className: "job-sql", textContent: job.sql }),
    el("h3", { textContent: "Recent runs" }),
    runsTable(runs),
  );
  $("job-detail").hidden = false;
}

function runsTable(runs) {
  if (!runs.length) return el("p", { className: "note", textContent: "This job hasn't run yet." });
  const head = el(
    "tr",
    {},
    ...["Started", "Status", "Took", "Error"].map((label) => el("th", { scope: "col", textContent: label })),
  );
  const rows = runs.map((run) =>
    el(
      "tr",
      {},
      el("td", {}, el("time", { dateTime: run.started_at, textContent: dateTime.format(new Date(run.started_at)) })),
      el("td", {}, statusNode(run)),
      el("td", { textContent: duration(run) }),
      el("td", { className: "run-error", textContent: run.error ?? "", title: run.error ?? "" }),
    ),
  );
  return el("table", { className: "grid runs-table" }, el("thead", {}, head), el("tbody", {}, ...rows));
}

async function jobAction(request) {
  $("job-detail").querySelectorAll("button").forEach((button) => (button.disabled = true));
  let message = null;
  try {
    await request();
  } catch (error) {
    if (signedOut(error)) return;
    message = error.message;
  }
  await loadJobs();
  if (message) {
    const panel = el("div", { className: "error-panel" }, el("pre", { textContent: message }));
    panel.setAttribute("role", "alert");
    $("job-detail").querySelector(".detail-header")?.after(panel);
  }
}

function openJobForm() {
  $("job-form").reset();
  $("job-form-error").textContent = "";
  $("job-form").hidden = false;
  $("new-job").hidden = true;
  $("job-name").focus();
}

function closeJobForm() {
  $("job-form").hidden = true;
  $("new-job").hidden = false;
}

$("new-job").addEventListener("click", openJobForm);
$("cancel-job").addEventListener("click", closeJobForm);

$("job-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const job = {
    name: $("job-name").value.trim(),
    schedule: $("job-schedule").value.trim(),
    sql: $("job-sql").value,
  };
  const missing = [["name", "job-name"], ["schedule", "job-schedule"], ["SQL", "job-sql"]].find(([, id]) => !$(id).value.trim());
  if (missing) {
    $("job-form-error").textContent = `Add the job's ${missing[0]}.`;
    $(missing[1]).focus();
    return;
  }
  const submit = event.currentTarget.querySelector("button[type=submit]");
  submit.disabled = true;
  try {
    await api("POST", "/api/jobs", job);
    closeJobForm();
    selectedJob = job.name;
    await loadJobs();
  } catch (error) {
    if (signedOut(error)) return;
    $("job-form-error").textContent = error.message;
  } finally {
    submit.disabled = false;
  }
});

$("job-sql").addEventListener("keydown", (event) => {
  if (event.key === "Enter" && (isMac ? event.metaKey : event.ctrlKey)) {
    event.preventDefault();
    $("job-form").requestSubmit();
  }
});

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
