//! The Jobs view: scheduled SQL, when it runs next and how its runs went.

use std::time::Duration;

use leptos::html::{Button, Input};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsValue;

use crate::api::{self, Job, Run};
use crate::app::{Session, State, View};
use crate::cron;
use crate::icon::{Glyph, Icon};

/// How often the page checks back while a run is going.
const POLL: Duration = Duration::from_secs(2);
/// The longest the page waits before checking again, in case the clock or the
/// schedule changed.
const MAX_WAIT: Duration = Duration::from_secs(600);

enum Listing {
    Loading,
    Loaded(Vec<Job>),
    Failed(String),
}

enum History {
    Loading,
    Loaded(Vec<Run>),
    Failed(String),
}

/// The page's state. It lives as long as the session, so switching views
/// keeps the list and the selected job.
#[derive(Clone, Copy)]
pub struct Jobs {
    state: State,
    listing: RwSignal<Listing>,
    selected: RwSignal<Option<String>>,
    history: RwSignal<History>,
    creating: RwSignal<bool>,
    /// A create, run, pause or delete is in flight.
    busy: RwSignal<bool>,
    /// Why the last action on the selected job failed.
    /// What failed, and the server's reason.
    problem: RwSignal<Option<(&'static str, String)>>,
    /// The time relative times are measured from, moved on every load.
    now: RwSignal<f64>,
    reload: StoredValue<Option<TimeoutHandle>>,
}

impl Jobs {
    pub fn new(state: State) -> Self {
        Self {
            state,
            listing: RwSignal::new(Listing::Loading),
            selected: RwSignal::new(None),
            history: RwSignal::new(History::Loading),
            creating: RwSignal::new(false),
            busy: RwSignal::new(false),
            problem: RwSignal::new(None),
            now: RwSignal::new(js_sys::Date::now()),
            reload: StoredValue::new(None),
        }
    }

    fn load(self) {
        spawn_local(async move {
            let jobs = api::jobs().await;
            if self.listing.is_disposed() {
                return;
            }
            self.now.set(js_sys::Date::now());
            match jobs {
                Ok(jobs) => {
                    let selected = self.selected.get_untracked();
                    if selected
                        .as_ref()
                        .is_some_and(|name| !jobs.iter().any(|job| &job.name == name))
                    {
                        self.selected.set(None);
                    }
                    self.listing.set(Listing::Loaded(jobs));
                    if let Some(name) = self.selected.get_untracked() {
                        self.load_history(&name).await;
                    }
                }
                Err(error) => {
                    if let Some(message) = self.state.failure(error) {
                        self.listing.set(Listing::Failed(message));
                    }
                }
            }
            self.schedule_reload();
        });
    }

    async fn load_history(self, name: &str) {
        let runs = api::runs(name).await;
        if self.history.is_disposed() || self.selected.get_untracked().as_deref() != Some(name) {
            return;
        }
        match runs {
            Ok(runs) => self.history.set(History::Loaded(runs)),
            Err(error) => {
                if let Some(message) = self.state.failure(error) {
                    self.history.set(History::Failed(message));
                }
            }
        }
    }

    /// Loads again while a run is going, so it finishes on screen, and when the
    /// next scheduled run is due, so the list never goes stale.
    fn schedule_reload(self) {
        if let Some(pending) = self.reload.get_value() {
            pending.clear();
        }
        self.reload.set_value(None);
        let running = self.listing.with_untracked(|listing| match listing {
            Listing::Loaded(jobs) => jobs
                .iter()
                .any(|job| job.last_run.as_ref().is_some_and(Run::is_running)),
            _ => false,
        }) || self.history.with_untracked(|history| match history {
            History::Loaded(runs) => runs.iter().any(Run::is_running),
            _ => false,
        });
        let delay = if running {
            POLL
        } else {
            let due = self.listing.with_untracked(|listing| match listing {
                Listing::Loaded(jobs) => jobs
                    .iter()
                    .filter(|job| !job.paused)
                    .filter_map(|job| job.next_run_at.as_deref())
                    .map(time_of)
                    .reduce(f64::min),
                _ => None,
            });
            let Some(due) = due else { return };
            // A second past the due time, so the run has started when we look.
            let wait = (due - js_sys::Date::now()).max(0.0) as u64 + 1000;
            Duration::from_millis(wait).clamp(POLL, MAX_WAIT)
        };
        let handle = set_timeout_with_handle(
            move || {
                if self.listing.is_disposed() {
                    return;
                }
                self.reload.set_value(None);
                if self.state.view.get_untracked() == View::Jobs
                    && self.state.session.get_untracked() == Session::SignedIn
                {
                    self.load();
                }
            },
            delay,
        );
        self.reload.set_value(handle.ok());
    }

    fn select(self, name: String) {
        if self.selected.get_untracked().as_ref() == Some(&name) {
            return;
        }
        self.problem.set(None);
        self.history.set(History::Loading);
        self.selected.set(Some(name.clone()));
        spawn_local(async move {
            self.load_history(&name).await;
            self.schedule_reload();
        });
    }

    /// Runs `action` against the API, then reloads. A failure shows on the
    /// selected job, or is handed to `failed` when there's a better place.
    fn act<T: 'static>(
        self,
        action: impl Future<Output = Result<T, api::Error>> + 'static,
        done: impl FnOnce(T) + 'static,
        failed: impl FnOnce(String) + 'static,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.problem.set(None);
        spawn_local(async move {
            let result = action.await;
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(value) => {
                    done(value);
                    self.load();
                }
                Err(error) => {
                    if let Some(message) = self.state.failure(error) {
                        failed(message);
                    }
                }
            }
        });
    }

    fn report(self, what: &'static str) -> impl FnOnce(String) {
        move |message| self.problem.set(Some((what, message)))
    }

    fn run_now(self, name: String) {
        self.act(
            async move { api::start_run(&name).await },
            drop,
            self.report("Couldn't start the run"),
        );
    }

    fn set_paused(self, name: String, paused: bool) {
        self.act(
            async move { api::pause_job(&name, paused).await },
            drop,
            self.report(if paused {
                "Couldn't pause the job"
            } else {
                "Couldn't resume the job"
            }),
        );
    }

    fn delete(self, name: String) {
        self.act(
            async move { api::delete_job(&name).await },
            move |()| self.selected.set(None),
            self.report("Couldn't delete the job"),
        );
    }
}

fn time_of(iso: &str) -> f64 {
    js_sys::Date::new(&JsValue::from_str(iso)).get_time()
}

/// "in 3 hours" or "5 minutes ago".
fn relative(at: f64, now: f64) -> String {
    let seconds = (at - now) / 1000.0;
    let span = seconds.abs();
    if span < 45.0 {
        return if seconds > 0.0 {
            "in a moment"
        } else {
            "just now"
        }
        .to_owned();
    }
    let (n, unit) = if span < 90.0 * 60.0 {
        ((span / 60.0).round(), "minute")
    } else if span < 36.0 * 3600.0 {
        ((span / 3600.0).round(), "hour")
    } else {
        ((span / 86400.0).round(), "day")
    };
    let s = if n == 1.0 { "" } else { "s" };
    if seconds > 0.0 {
        format!("in {n} {unit}{s}")
    } else {
        format!("{n} {unit}{s} ago")
    }
}

/// A schedule in words where it's a common one, or as cron.
fn schedule(cron: &str) -> AnyView {
    match cron::describe(cron) {
        Some(words) => view! { <span title=cron.to_owned()>{words}</span> }.into_any(),
        None => view! { <code>{cron.to_owned()}</code>" UTC" }.into_any(),
    }
}

/// How long a run took, or nothing while it's still going.
fn took(run: &Run) -> Option<String> {
    let seconds = (time_of(run.finished_at.as_deref()?) - time_of(&run.started_at)) / 1000.0;
    Some(match seconds {
        s if s < 0.001 => "under 1 ms".to_owned(),
        s if s < 1.0 => format!("{:.0} ms", s * 1000.0),
        s if s < 10.0 => format!("{s:.1} s"),
        s if s < 90.0 => format!("{s:.0} s"),
        s => format!("{:.0} min", s / 60.0),
    })
}

#[component]
fn When(iso: String, now: RwSignal<f64>) -> impl IntoView {
    let at = time_of(&iso);
    let full = js_sys::Date::new(&JsValue::from_f64(at))
        .to_locale_string("default", &JsValue::UNDEFINED)
        .as_string();
    view! {
        <time datetime=iso title=full>
            {move || relative(at, now.get())}
        </time>
    }
}

#[component]
fn Status(run: Option<Run>) -> impl IntoView {
    let Some(run) = run else {
        return view! { <span class="muted">"Never run"</span> }.into_any();
    };
    let label = match run.status.as_str() {
        "succeeded" => "Succeeded",
        "failed" => "Failed",
        _ => "Running",
    };
    view! { <span class=format!("status {}", run.status)>{label}</span> }.into_any()
}

#[component]
pub fn JobsPage() -> impl IntoView {
    let jobs = expect_context::<Jobs>();
    jobs.load();
    // Keeps "in 3 minutes" honest while the page sits open.
    let tick = set_interval_with_handle(
        move || jobs.now.set(js_sys::Date::now()),
        Duration::from_secs(30),
    );
    on_cleanup(move || {
        if let Ok(tick) = tick {
            tick.clear();
        }
    });

    view! {
        <main class="jobs-view">
            <header class="page-header">
                <div>
                    <h1>"Jobs"</h1>
                    <p class="page-note">"SQL that runs on a schedule while the server is up."</p>
                </div>
                <button
                    class="button primary"
                    type="button"
                    disabled=move || jobs.creating.get()
                    on:click=move |_| jobs.creating.set(true)
                >
                    <Icon glyph=Glyph::Plus/>
                    "New job"
                </button>
            </header>
            <Show when=move || jobs.creating.get()>
                <JobForm/>
            </Show>
            <JobList/>
            <JobDetail/>
        </main>
    }
}

#[component]
fn JobList() -> impl IntoView {
    let jobs = expect_context::<Jobs>();
    move || {
        jobs.listing.with(|listing| match listing {
            Listing::Loading => view! { <p class="page-text muted">"Loading jobs…"</p> }.into_any(),
            Listing::Failed(message) => view! {
                <div class="error-panel page-text" role="alert">
                    <strong>"Couldn't load the jobs"</strong>
                    <p>{message.clone()}</p>
                </div>
            }
            .into_any(),
            Listing::Loaded(list) if list.is_empty() => view! {
                <div class="jobs-empty">
                    <p>"No jobs yet."</p>
                    <p class="muted">
                        "A job runs SQL on a cron schedule, like a nightly rollup into a summary table."
                    </p>
                </div>
            }
            .into_any(),
            Listing::Loaded(list) => {
                let rows = list.iter().cloned().map(|job| view! { <JobRow job/> }).collect_view();
                view! {
                    <div class="jobs-list">
                        <table class="grid jobs-table">
                            <thead>
                                <tr>
                                    <th scope="col">"Name"</th>
                                    <th scope="col">"Schedule"</th>
                                    <th scope="col">"Next run"</th>
                                    <th scope="col">"Last run"</th>
                                </tr>
                            </thead>
                            <tbody>{rows}</tbody>
                        </table>
                    </div>
                }
                .into_any()
            }
        })
    }
}

#[component]
fn JobRow(job: Job) -> impl IntoView {
    let jobs = expect_context::<Jobs>();
    let name = job.name.clone();
    let selected = Memo::new({
        let name = name.clone();
        move |_| jobs.selected.get().as_ref() == Some(&name)
    });
    let next = match (job.paused, job.next_run_at) {
        (true, _) => view! { <span class="badge">"Paused"</span> }.into_any(),
        (false, Some(at)) => view! { <When iso=at now=jobs.now/> }.into_any(),
        (false, None) => ().into_any(),
    };
    let pick = StoredValue::new(name.clone());
    let pick = move || jobs.select(pick.get_value());
    view! {
        <tr class:selected=selected on:click=move |_| pick()>
            <td>
                <button
                    class="job-name"
                    type="button"
                    aria-current=move || selected.get().then_some("true")
                    on:click=move |event| {
                        event.stop_propagation();
                        pick();
                    }
                >
                    {name}
                </button>
            </td>
            <td>{schedule(&job.schedule)}</td>
            <td>{next}</td>
            <td><Status run=job.last_run/></td>
        </tr>
    }
}

#[component]
fn JobForm() -> impl IntoView {
    let jobs = expect_context::<Jobs>();
    let name = RwSignal::new(String::new());
    let schedule = RwSignal::new(String::new());
    let sql = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let first = NodeRef::<Input>::new();
    Effect::new(move |_| {
        if let Some(input) = first.get() {
            let _ = input.focus();
        }
    });

    let close = move || jobs.creating.set(false);
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let (name, schedule, sql) = (
            name.get_untracked().trim().to_owned(),
            schedule.get_untracked().trim().to_owned(),
            sql.get_untracked().trim().to_owned(),
        );
        if name.is_empty() || schedule.is_empty() || sql.is_empty() {
            error.set(Some("Give the job a name, a schedule and some SQL.".into()));
            return;
        }
        error.set(None);
        jobs.act(
            async move { api::create_job(&name, &schedule, &sql).await },
            move |job| {
                jobs.creating.set(false);
                jobs.select(job.name);
            },
            move |message| error.set(Some(message)),
        );
    };

    view! {
        <form
            class="job-form"
            novalidate
            aria-labelledby="job-form-title"
            on:submit=submit
            on:keydown=move |event| {
                if event.key() == "Escape" {
                    close();
                }
            }
        >
            <h2 id="job-form-title">"New job"</h2>
            <div class="field">
                <label for="job-name">"Name"</label>
                <input
                    id="job-name"
                    autocomplete="off"
                    spellcheck="false"
                    maxlength="64"
                    aria-describedby="job-name-hint"
                    node_ref=first
                    bind:value=name
                />
                <p id="job-name-hint" class="field-hint">"Letters, digits, dashes and underscores."</p>
            </div>
            <div class="field">
                <label for="job-schedule">"Schedule"</label>
                <input
                    id="job-schedule"
                    autocomplete="off"
                    spellcheck="false"
                    placeholder="0 2 * * *"
                    aria-describedby="job-schedule-hint"
                    bind:value=schedule
                />
                <p id="job-schedule-hint" class="field-hint">
                    "Cron in UTC: minute, hour, day of month, month and day of week. "
                    <code>"0 2 * * *"</code>
                    " runs at 02:00 every day."
                </p>
            </div>
            <div class="field">
                <label for="job-sql">"SQL"</label>
                <textarea
                    id="job-sql"
                    rows="6"
                    spellcheck="false"
                    autocapitalize="off"
                    placeholder="INSERT INTO daily_totals SELECT current_date, count(*) FROM orders"
                    bind:value=sql
                ></textarea>
            </div>
            <p class="field-error" role="alert">{move || error.get()}</p>
            <div class="form-actions">
                <button class="button primary" type="submit" disabled=move || jobs.busy.get()>
                    {move || if jobs.busy.get() { "Creating…" } else { "Create job" }}
                </button>
                <button class="button" type="button" on:click=move |_| close()>
                    "Cancel"
                </button>
            </div>
        </form>
    }
}

#[component]
fn JobDetail() -> impl IntoView {
    let jobs = expect_context::<Jobs>();
    let job = move || {
        let name = jobs.selected.get()?;
        jobs.listing.with(|listing| match listing {
            Listing::Loaded(list) => list.iter().find(|job| job.name == name).cloned(),
            _ => None,
        })
    };
    move || job().map(|job| view! { <Detail job/> })
}

#[component]
fn Detail(job: Job) -> impl IntoView {
    let jobs = expect_context::<Jobs>();
    let confirming = RwSignal::new(false);
    let keep = NodeRef::<Button>::new();
    let remove = NodeRef::<Button>::new();
    // Swapping the buttons drops focus, so hand it to whichever one replaced it.
    let toggled = StoredValue::new(false);
    Effect::new(move |_| {
        let target = if confirming.get() {
            keep.get()
        } else {
            remove.get()
        };
        if let Some(button) = target.filter(|_| toggled.get_value()) {
            let _ = button.focus();
        }
    });
    let confirm = move |on: bool| {
        toggled.set_value(true);
        confirming.set(on);
    };
    let running = job.last_run.as_ref().is_some_and(Run::is_running);
    let (name, paused) = (job.name.clone(), job.paused);

    let actions = {
        let (run, pause, delete) = (name.clone(), name.clone(), name.clone());
        move || {
            if confirming.get() {
                let delete = delete.clone();
                view! {
                    <div
                        class="detail-actions confirm"
                        role="group"
                        aria-label="Confirm delete"
                        on:keydown=move |event| {
                            if event.key() == "Escape" {
                                confirm(false);
                            }
                        }
                    >
                        <span>"Delete this job and its run history?"</span>
                        <button
                            class="button danger"
                            type="button"
                            disabled=move || jobs.busy.get()
                            on:click=move |_| jobs.delete(delete.clone())
                        >
                            "Delete job"
                        </button>
                        <button class="button" type="button" node_ref=keep on:click=move |_| confirm(false)>
                            "Keep it"
                        </button>
                    </div>
                }
                .into_any()
            } else {
                let (run, pause) = (run.clone(), pause.clone());
                view! {
                    <div class="detail-actions">
                        <button
                            class="button"
                            type="button"
                            disabled=move || running || jobs.busy.get()
                            on:click=move |_| jobs.run_now(run.clone())
                        >
                            <Icon glyph=Glyph::Play/>
                            {if running { "Running…" } else { "Run now" }}
                        </button>
                        <button
                            class="button"
                            type="button"
                            disabled=move || jobs.busy.get()
                            on:click=move |_| jobs.set_paused(pause.clone(), !paused)
                        >
                            {if paused {
                                view! { <Icon glyph=Glyph::Play/> "Resume" }.into_any()
                            } else {
                                view! { <Icon glyph=Glyph::Pause/> "Pause" }.into_any()
                            }}
                        </button>
                        <button
                            class="button danger"
                            type="button"
                            disabled=move || jobs.busy.get()
                            node_ref=remove
                            on:click=move |_| confirm(true)
                        >
                            <Icon glyph=Glyph::Trash/>
                            "Delete"
                        </button>
                    </div>
                }
                .into_any()
            }
        }
    };

    let next = match job.next_run_at {
        Some(at) if !paused => view! { <When iso=at now=jobs.now/> }.into_any(),
        _ => view! { <span class="muted">"Paused"</span> }.into_any(),
    };

    view! {
        <section class="job-detail" aria-labelledby="job-detail-title">
            <header class="detail-header">
                <h2 id="job-detail-title">
                    {name}
                    {paused.then(|| view! { <span class="badge">"Paused"</span> })}
                </h2>
                {actions}
            </header>
            {move || jobs.problem.get().map(|(what, message)| view! {
                <div class="error-panel" role="alert">
                    <strong>{what}</strong>
                    <p>{message}</p>
                </div>
            })}
            <dl class="facts">
                <dt>"Schedule"</dt>
                <dd>
                    {schedule(&job.schedule)}
                    {cron::describe(&job.schedule).map(|_| view! { <code class="cron">{job.schedule.clone()}</code> })}
                </dd>
                <dt>"Next run"</dt>
                <dd>{next}</dd>
                <dt>"Created"</dt>
                <dd><When iso=job.created_at now=jobs.now/></dd>
            </dl>
            <pre class="job-sql">{job.sql}</pre>
            <h3>"Recent runs"</h3>
            <RunHistory/>
        </section>
    }
}

#[component]
fn RunHistory() -> impl IntoView {
    let jobs = expect_context::<Jobs>();
    move || {
        jobs.history.with(|history| match history {
            History::Loading => view! { <p class="muted">"Loading runs…"</p> }.into_any(),
            History::Failed(message) => {
                view! { <p class="field-error">{message.clone()}</p> }.into_any()
            }
            History::Loaded(runs) if runs.is_empty() => view! {
                <p class="muted">"No runs yet. Run it now or wait for its schedule."</p>
            }
            .into_any(),
            History::Loaded(runs) => {
                let rows = runs
                    .iter()
                    .cloned()
                    .map(|run| {
                        let took = took(&run);
                        let error = run.error.clone();
                        let failed = error.is_some();
                        view! {
                            <tr class:has-error=failed>
                                <td><Status run=Some(run.clone())/></td>
                                <td><When iso=run.started_at now=jobs.now/></td>
                                <td class="number">{took}</td>
                            </tr>
                            {error.map(|error| view! {
                                <tr class="run-error">
                                    <td colspan="3">{error}</td>
                                </tr>
                            })}
                        }
                    })
                    .collect_view();
                view! {
                    <div class="runs">
                        <table class="grid runs-table">
                            <thead>
                                <tr>
                                    <th scope="col">"Status"</th>
                                    <th scope="col">"Started"</th>
                                    <th scope="col" class="number">"Took"</th>
                                </tr>
                            </thead>
                            <tbody>{rows}</tbody>
                        </table>
                    </div>
                }
                .into_any()
            }
        })
    }
}
