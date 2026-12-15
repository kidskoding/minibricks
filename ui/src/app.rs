use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsValue;

use crate::api::{self, ResultSet};
use crate::editor::Editor;
use crate::icon::{Brand, Glyph, Icon};
use crate::jobs::{Jobs, JobsPage};
use crate::results::Results;
use crate::sign_in::SignIn;
use crate::storage;
use crate::tree::{self, Tree, TreeData};

const EXPIRED: &str = "Your sign-in stopped working. Sign in again.";

/// The page on screen, kept in the URL's hash so a reload or the back button
/// keeps your place.
#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Query,
    Jobs,
}

impl View {
    fn current() -> Self {
        match window().location().hash().as_deref() {
            Ok("#jobs") => Self::Jobs,
            _ => Self::Query,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Session {
    /// A saved token is being checked.
    Starting,
    SignedOut,
    SignedIn,
}

pub enum Output {
    Empty,
    /// Every statement ran and none returned rows.
    Nothing {
        statements: usize,
        seconds: f64,
    },
    /// The statements that returned rows, with their position in the query.
    Sets {
        sets: Vec<(usize, ResultSet)>,
        seconds: f64,
    },
    Failed(String),
}

/// Everything the views share. It's all signals, so it's cheap to copy into
/// event handlers.
#[derive(Clone, Copy)]
pub struct State {
    pub session: RwSignal<Session>,
    pub view: RwSignal<View>,
    /// Shown on the sign-in form.
    pub notice: RwSignal<Option<String>>,
    pub tree: RwSignal<TreeData>,
    pub refreshing: RwSignal<bool>,
    pub query: RwSignal<String>,
    pub output: RwSignal<Output>,
    /// Which of the result sets is on screen.
    pub shown: RwSignal<usize>,
    pub running: RwSignal<bool>,
    /// On phones the table list folds away so the editor has room.
    pub tables_open: RwSignal<bool>,
}

impl State {
    fn new() -> Self {
        Self {
            session: RwSignal::new(Session::Starting),
            view: RwSignal::new(View::current()),
            notice: RwSignal::new(None),
            tree: RwSignal::new(TreeData::Loaded(Vec::new())),
            refreshing: RwSignal::new(false),
            query: RwSignal::new(storage::get(storage::QUERY).unwrap_or_default()),
            output: RwSignal::new(Output::Empty),
            shown: RwSignal::new(0),
            running: RwSignal::new(false),
            tables_open: RwSignal::new(false),
        }
    }

    fn start(self) {
        take_link_token();
        if storage::get(storage::TOKEN).is_none() {
            self.session.set(Session::SignedOut);
            return;
        }
        spawn_local(async move {
            match self.load_tree().await {
                Ok(()) => self.session.set(Session::SignedIn),
                Err(api::Error::Unauthorized) => self.sign_out(Some(EXPIRED)),
                Err(api::Error::Failed(message)) => {
                    self.tree.set(TreeData::Failed(message));
                    self.session.set(Session::SignedIn);
                }
            }
        });
    }

    pub fn sign_out(self, notice: Option<&str>) {
        storage::remove(storage::TOKEN);
        self.notice.set(notice.map(str::to_owned));
        self.session.set(Session::SignedOut);
    }

    /// Signs out if the token stopped working, and otherwise returns the
    /// message to show.
    pub fn failure(self, error: api::Error) -> Option<String> {
        match error {
            api::Error::Unauthorized => {
                self.sign_out(Some(EXPIRED));
                None
            }
            api::Error::Failed(message) => Some(message),
        }
    }

    pub async fn load_tree(self) -> Result<(), api::Error> {
        self.refreshing.set(true);
        let results = api::sql(tree::QUERY).await;
        self.refreshing.set(false);
        if let [Some(schemas), Some(tables)] = results?.as_slice() {
            self.tree
                .set(TreeData::Loaded(tree::catalogs(schemas, tables)));
        }
        Ok(())
    }

    pub fn refresh(self) {
        spawn_local(async move {
            if let Err(error) = self.load_tree().await
                && let Some(message) = self.failure(error)
            {
                self.tree.set(TreeData::Failed(message));
            }
        });
    }

    pub fn run(self, sql: String) {
        if self.running.get_untracked() || sql.trim().is_empty() {
            return;
        }
        self.running.set(true);
        spawn_local(async move {
            let started = js_sys::Date::now();
            let results = api::sql(&sql).await;
            let seconds = (js_sys::Date::now() - started) / 1000.0;
            self.running.set(false);
            match results {
                Ok(results) => {
                    // CREATE and DROP come back as None, so the tree may be stale.
                    if results.iter().any(Option::is_none) {
                        spawn_local(async move {
                            let _ = self.load_tree().await;
                        });
                    }
                    self.show(results, seconds);
                }
                Err(error) => {
                    if let Some(message) = self.failure(error) {
                        self.output.set(Output::Failed(message));
                    }
                }
            }
        });
    }

    /// Fills the editor with a query for the first rows of a table, and runs it.
    pub fn preview(self, table: &str) {
        if self.view.get_untracked() != View::Query {
            let _ = window().location().set_hash("query");
            self.view.set(View::Query);
        }
        self.tables_open.set(false);
        let sql = format!("SELECT * FROM {table} LIMIT 100");
        self.set_query(sql.clone());
        self.run(sql);
    }

    pub fn set_query(self, query: String) {
        storage::set(storage::QUERY, &query);
        self.query.set(query);
    }

    fn show(self, results: Vec<Option<ResultSet>>, seconds: f64) {
        let statements = results.len();
        let sets: Vec<_> = results
            .into_iter()
            .enumerate()
            .filter_map(|(index, set)| Some((index, set?)))
            .collect();
        if sets.is_empty() {
            self.output.set(Output::Nothing {
                statements,
                seconds,
            });
        } else {
            self.shown.set(sets.len() - 1);
            self.output.set(Output::Sets { sets, seconds });
        }
    }
}

/// Saves the token from the link `minibricks serve` prints, then takes it out
/// of the address bar so it isn't left in the history.
fn take_link_token() {
    let location = window().location();
    let Some(token) = location
        .hash()
        .ok()
        .and_then(|hash| hash.strip_prefix("#token=").map(str::to_owned))
    else {
        return;
    };
    storage::set(storage::TOKEN, &token);
    if let (Ok(history), Ok(path)) = (window().history(), location.pathname()) {
        let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&path));
    }
}

#[component]
pub fn App() -> impl IntoView {
    let state = State::new();
    provide_context(state);
    state.start();
    let listener = window_event_listener(leptos::ev::hashchange, move |_| {
        state.view.set(View::current());
        state.tables_open.set(false);
    });
    on_cleanup(move || listener.remove());

    move || match state.session.get() {
        Session::Starting => ().into_any(),
        Session::SignedOut => view! { <SignIn/> }.into_any(),
        Session::SignedIn => view! { <Workspace/> }.into_any(),
    }
}

#[component]
fn Workspace() -> impl IntoView {
    let state = expect_context::<State>();
    provide_context(Jobs::new(state));
    let current = move |view: View| (state.view.get() == view).then_some("page");
    view! {
        <div class="app">
            <div class="sidebar">
                <header class="sidebar-header">
                    <Brand/>
                </header>
                <nav class="views" aria-label="Views">
                    <a class="view-link" href="#query" aria-current=move || current(View::Query)>
                        <Icon glyph=Glyph::Query/>
                        "SQL editor"
                    </a>
                    <a class="view-link" href="#jobs" aria-current=move || current(View::Jobs)>
                        <Icon glyph=Glyph::Clock/>
                        "Jobs"
                    </a>
                </nav>
                <section
                    class="sidebar-tables"
                    class:open=move || state.tables_open.get()
                    aria-label="Tables"
                >
                    <div class="sidebar-section">
                        <h2>"Tables"</h2>
                        <button
                            class="tables-toggle"
                            type="button"
                            aria-expanded=move || state.tables_open.get().to_string()
                            on:click=move |_| state.tables_open.update(|open| *open = !*open)
                        >
                            "Tables"
                        </button>
                        <button
                            class="icon-button"
                            type="button"
                            title="Refresh tables"
                            aria-label="Refresh tables"
                            aria-busy=move || state.refreshing.get().then_some("true")
                            on:click=move |_| state.refresh()
                        >
                            <Icon glyph=Glyph::Refresh/>
                        </button>
                    </div>
                    <Tree/>
                </section>
                <footer class="sidebar-footer">
                    <button class="ghost-button" type="button" on:click=move |_| state.sign_out(None)>
                        <Icon glyph=Glyph::SignOut/>
                        "Sign out"
                    </button>
                </footer>
            </div>
            {move || match state.view.get() {
                View::Query => view! {
                    <main class="workspace">
                        <Editor/>
                        <Results/>
                    </main>
                }
                .into_any(),
                View::Jobs => view! { <JobsPage/> }.into_any(),
            }}
        </div>
    }
}
