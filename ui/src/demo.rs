//! The demo build answers only the queries it recorded, so it lists the ones
//! worth trying in the page and the UI offers them.

use leptos::prelude::*;
use serde::Deserialize;

use crate::app::State;
use crate::sql;

#[derive(Clone, Deserialize)]
pub struct Example {
    pub title: String,
    pub sql: String,
}

/// The demo's build marks its page this way.
pub fn is_demo() -> bool {
    document()
        .query_selector("meta[name=minibricks-demo]")
        .is_ok_and(|meta| meta.is_some())
}

fn examples() -> Vec<Example> {
    document()
        .get_element_by_id("minibricks-examples")
        .and_then(|script| script.text_content())
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

/// Sample queries that fill the editor and run when picked.
#[component]
pub fn Examples() -> impl IntoView {
    let state = expect_context::<State>();
    let rows = examples()
        .into_iter()
        .map(|Example { title, sql }| {
            let code = sql::highlight(&sql);
            let pick = move |_| {
                state.set_query(sql.clone());
                state.run(sql.clone());
            };
            view! {
                <li>
                    <button
                        class="example"
                        type="button"
                        on:click=pick
                        disabled=move || state.running.get()
                    >
                        <span class="example-title">{title}</span>
                        <code class="sql" inner_html=code></code>
                    </button>
                </li>
            }
        })
        .collect_view();
    view! { <ul class="examples">{rows}</ul> }
}
