use leptos::html::Div;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;

use crate::alert::Alert;
use crate::api::{self, ResultSet};
use crate::app::{Output, State};
use crate::demo::{self, Examples};
use crate::tree::TreeData;
use crate::types;

const SAMPLE_QUERY: &str = "SELECT city, count(*) AS trips, round(avg(fare), 2) AS average_fare
FROM samples.trips
GROUP BY city
ORDER BY trips DESC";

/// Formats a count like "1,204 rows".
fn count(n: usize, word: &str) -> String {
    let digits = n.to_string();
    let mut grouped = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    let s = if n == 1 { "" } else { "s" };
    format!("{grouped} {word}{s}")
}

fn seconds(seconds: f64) -> String {
    format!("{seconds:.2} s")
}

#[component]
pub fn Results() -> impl IntoView {
    let state = expect_context::<State>();
    let body = NodeRef::<Div>::new();
    Effect::new(move |_| {
        state.output.track();
        state.shown.track();
        if let Some(body) = body.get_untracked() {
            body.set_scroll_top(0);
        }
    });

    let tabs = move || {
        state.output.with(|output| match output {
            Output::Sets { sets, .. } if sets.len() > 1 => {
                let tabs = sets
                    .iter()
                    .enumerate()
                    .map(|(position, (index, _))| {
                        view! {
                            <button
                                class="tab"
                                type="button"
                                aria-pressed=move || (state.shown.get() == position).to_string()
                                on:click=move |_| state.shown.set(position)
                            >
                                {format!("Statement {}", index + 1)}
                            </button>
                        }
                    })
                    .collect_view();
                Some(view! { <div class="tabs" role="group" aria-label="Statement results">{tabs}</div> })
            }
            _ => None,
        })
    };

    let meta = move || -> Option<AnyView> {
        if state.running.get() {
            return Some("Running…".into_any());
        }
        state.output.with(|output| match output {
            Output::Nothing { seconds: s, .. } => Some(seconds(*s).into_any()),
            Output::Sets { sets, seconds: s } => {
                let set = &sets.get(state.shown.get())?.1;
                Some(
                    view! {
                        <span>{count(set.rows.len(), "row")}</span>
                        <span>{seconds(*s)}</span>
                        {set.truncated.then(|| view! {
                            <span class="warning">
                                "Only the first rows are shown. Add a LIMIT to see a specific slice."
                            </span>
                        })}
                    }
                    .into_any(),
                )
            }
            Output::Empty | Output::Failed(_) => None,
        })
    };

    let content = move || {
        state.output.with(|output| match output {
            Output::Empty if demo::is_demo() => view! {
                <div class="empty">
                    <p>"This demo runs on sample data. Preview a table from the list, or try one of these:"</p>
                    <Examples/>
                </div>
            }
            .into_any(),
            Output::Empty if state.tree.with(TreeData::is_empty) => view! { <FirstRun/> }.into_any(),
            Output::Empty => view! {
                <p class="empty">
                    "Write a query and press Run, or pick a table from the list to see its first rows."
                </p>
            }
            .into_any(),
            Output::Nothing { statements, .. } => {
                let done = match statements {
                    1 => "Done.".to_owned(),
                    n => format!("Ran {}.", count(*n, "statement")),
                };
                view! { <p class="empty">{format!("{done} Nothing to show.")}</p> }.into_any()
            }
            Output::Failed(message) if demo::is_demo() => view! {
                <Alert title="The demo can't run that query" message=message.clone()>
                    <Examples/>
                </Alert>
            }
            .into_any(),
            Output::Failed(message) => {
                view! { <Alert title="The query failed" message=message.clone()/> }.into_any()
            }
            Output::Sets { sets, .. } => match sets.get(state.shown.get()) {
                Some((_, set)) => grid(set).into_any(),
                None => ().into_any(),
            },
        })
    };

    view! {
        <section class="results" aria-label="Results">
            {tabs}
            <div class="result-meta" aria-live="polite">{meta}</div>
            <div class="result-body" node_ref=body aria-busy=move || state.running.get().then_some("true")>
                {content}
            </div>
        </section>
    }
}

/// What an empty warehouse shows in place of results: a way to get tables to
/// query without finding a file first.
#[component]
fn FirstRun() -> impl IntoView {
    let state = expect_context::<State>();
    let adding = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);

    let add = move |_| {
        adding.set(true);
        error.set(None);
        spawn_local(async move {
            let added = api::add_samples().await;
            adding.set(false);
            match added {
                Ok(()) => {
                    state.refresh();
                    state.set_query(SAMPLE_QUERY.into());
                    state.run(SAMPLE_QUERY.into());
                }
                Err(failure) => error.set(state.failure(failure)),
            }
        });
    };

    view! {
        <div class="empty first-run">
            <p class="first-run-title">"There are no tables yet."</p>
            <p>
                "Add three small sample tables to try a query, or read a file by its path with "
                <code>"SELECT * FROM 'data.csv'"</code> "."
            </p>
            {move || error.get().map(|message| view! {
                <Alert title="Couldn't add the sample tables" message/>
            })}
            <button
                class="button primary"
                type="button"
                on:click=add
                disabled=move || adding.get() || state.running.get()
            >
                {move || if adding.get() { "Adding…" } else { "Add sample tables" }}
            </button>
        </div>
    }
}

/// How a column's values are shown.
#[derive(Clone, Copy)]
enum Format {
    Text,
    Number,
    /// Floats share one number of decimals so they line up.
    Float(usize),
    Timestamp,
}

fn format(set: &ResultSet, index: usize) -> Format {
    let data_type = &set.columns[index].data_type;
    if types::is_float(data_type) {
        let values = set.rows.iter().filter_map(|row| match row.get(index) {
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        });
        Format::Float(types::decimals(values))
    } else if types::is_numeric(data_type) {
        Format::Number
    } else if types::is_timestamp(data_type) {
        Format::Timestamp
    } else {
        Format::Text
    }
}

fn grid(set: &ResultSet) -> impl IntoView + use<> {
    let formats: Vec<Format> = (0..set.columns.len()).map(|i| format(set, i)).collect();
    let head = set
        .columns
        .iter()
        .zip(&formats)
        .map(|(column, format)| {
            view! {
                <th scope="col" class:number=is_number(*format)>
                    <span class="name">{column.name.clone()}</span>
                    <span class="type" title=column.data_type.clone()>
                        {types::sql_name(&column.data_type)}
                    </span>
                </th>
            }
        })
        .collect_view();
    let rows = set
        .rows
        .iter()
        .map(|row| {
            let cells = row
                .iter()
                .zip(&formats)
                .map(|(value, &format)| cell(value, format))
                .collect_view();
            view! { <tr>{cells}</tr> }
        })
        .collect_view();
    view! {
        <table class="grid">
            <thead>
                <tr>{head}</tr>
            </thead>
            <tbody>{rows}</tbody>
        </table>
        {set.rows.is_empty().then(|| view! { <p class="empty">"The query returned no rows."</p> })}
    }
}

fn is_number(format: Format) -> bool {
    matches!(format, Format::Number | Format::Float(_))
}

fn cell(value: &Value, format: Format) -> AnyView {
    let text = match (value, format) {
        (Value::Null, _) => return view! { <td class="null">"null"</td> }.into_any(),
        (Value::Number(n), Format::Float(decimals)) => types::pad(&n.to_string(), decimals),
        // 2026-12-01T07:01:00 reads more easily with a space.
        (Value::String(text), Format::Timestamp) => text.replacen('T', " ", 1),
        (Value::String(text), _) => text.clone(),
        (value, _) => value.to_string(),
    };
    let title = (text.chars().count() > 40).then(|| text.clone());
    view! { <td class:number=is_number(format) title=title>{text}</td> }.into_any()
}
