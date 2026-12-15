use leptos::html::Div;
use leptos::prelude::*;
use serde_json::Value;

use crate::api::ResultSet;
use crate::app::{Output, State};
use crate::editor::is_mac;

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

fn is_numeric(data_type: &str) -> bool {
    let unsigned = data_type.strip_prefix('U').unwrap_or(data_type);
    let sized = |prefix: &str, name: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    sized("Int", unsigned) || sized("Float", data_type) || data_type.starts_with("Decimal")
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
            Output::Empty => {
                let key = if is_mac() { "⌘ Enter" } else { "Ctrl Enter" };
                view! {
                    <p class="empty">
                        {format!("Write a query and press {key} to run it, or preview a table from the list.")}
                    </p>
                }
                .into_any()
            }
            Output::Nothing { statements, .. } => {
                let done = match statements {
                    1 => "Done.".to_owned(),
                    n => format!("Ran {}.", count(*n, "statement")),
                };
                view! { <p class="empty">{format!("{done} Nothing to show.")}</p> }.into_any()
            }
            Output::Failed(message) => view! {
                <div class="error-panel" role="alert">
                    <strong>"The query failed"</strong>
                    <pre>{message.clone()}</pre>
                </div>
            }
            .into_any(),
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

fn grid(set: &ResultSet) -> impl IntoView + use<> {
    let numeric: Vec<bool> = set
        .columns
        .iter()
        .map(|c| is_numeric(&c.data_type))
        .collect();
    let head = set
        .columns
        .iter()
        .zip(&numeric)
        .map(|(column, &number)| {
            view! {
                <th scope="col" class:number=number>
                    {column.name.clone()}
                    <span class="type">{column.data_type.clone()}</span>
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
                .zip(&numeric)
                .map(|(value, &number)| cell(value, number))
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

fn cell(value: &Value, number: bool) -> AnyView {
    let text = match value {
        Value::Null => return view! { <td class="null">"null"</td> }.into_any(),
        Value::String(text) => text.clone(),
        value => value.to_string(),
    };
    let title = (text.chars().count() > 40).then(|| text.clone());
    view! { <td class:number=number title=title>{text}</td> }.into_any()
}
