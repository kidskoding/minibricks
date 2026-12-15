use leptos::html::Textarea;
use leptos::prelude::*;
use web_sys::HtmlTextAreaElement;

use crate::app::State;
use crate::icon::{Glyph, Icon};
use crate::sql;

fn is_mac() -> bool {
    let platform = window().navigator().platform().unwrap_or_default();
    ["Mac", "iPhone", "iPad"]
        .iter()
        .any(|name| platform.contains(name))
}

/// The selected text, or all of it when nothing is selected.
fn selected(editor: &HtmlTextAreaElement) -> String {
    let value = editor.value();
    let start = editor.selection_start().ok().flatten().unwrap_or(0) as usize;
    let end = editor.selection_end().ok().flatten().unwrap_or(0) as usize;
    // Selection offsets count UTF-16 code units.
    let units: Vec<u16> = value.encode_utf16().collect();
    let selection = String::from_utf16_lossy(units.get(start..end).unwrap_or_default());
    if selection.trim().is_empty() {
        value
    } else {
        selection
    }
}

#[component]
pub fn Editor() -> impl IntoView {
    let state = expect_context::<State>();
    let editor = NodeRef::<Textarea>::new();
    Effect::new(move |_| {
        if let Some(editor) = editor.get() {
            let _ = editor.focus();
        }
    });

    // The coloured copy under the textarea follows it as it scrolls.
    let scroll = RwSignal::new((0, 0));
    let count = Memo::new(move |_| state.query.with(|query| query.split('\n').count()));
    let lines = move || {
        (1..=count.get())
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };

    let mac = is_mac();
    let run = move || {
        if let Some(editor) = editor.get_untracked() {
            state.run(selected(&editor));
        }
    };
    let keydown = move |event: leptos::ev::KeyboardEvent| {
        if event.key() == "Enter"
            && if mac {
                event.meta_key()
            } else {
                event.ctrl_key()
            }
        {
            event.prevent_default();
            run();
        }
    };

    view! {
        <section class="editor" aria-label="SQL editor">
            <label for="query" class="visually-hidden">
                "SQL"
            </label>
            <div class="code" style=("--lines", move || count.get().to_string())>
                <pre
                    class="lines"
                    aria-hidden="true"
                    style:transform=move || format!("translateY({}px)", -scroll.get().1)
                >
                    {lines}
                </pre>
                <div class="code-text">
                    <pre
                        aria-hidden="true"
                        style:transform=move || {
                            let (left, top) = scroll.get();
                            format!("translate({}px, {}px)", -left, -top)
                        }
                        inner_html=move || state.query.with(|query| sql::highlight(query))
                    ></pre>
                    <textarea
                        id="query"
                        wrap="off"
                        spellcheck="false"
                        autocapitalize="off"
                        autocomplete="off"
                        placeholder="SELECT * FROM schema.table LIMIT 100"
                        node_ref=editor
                        prop:value=move || state.query.get()
                        on:input=move |event| state.set_query(event_target_value(&event))
                        on:keydown=keydown
                        on:scroll=move |_| {
                            if let Some(editor) = editor.get_untracked() {
                                scroll.set((editor.scroll_left(), editor.scroll_top()));
                            }
                        }
                    ></textarea>
                </div>
            </div>
            <div class="toolbar">
                <button
                    class="button primary"
                    type="button"
                    aria-keyshortcuts=if mac { "Meta+Enter" } else { "Control+Enter" }
                    disabled=move || state.running.get()
                    on:click=move |_| run()
                >
                    <Icon glyph=Glyph::Play/>
                    "Run"
                </button>
                <span class="shortcut" aria-hidden="true">
                    <kbd>{if mac { "⌘" } else { "Ctrl" }}</kbd>
                    <kbd>"Enter"</kbd>
                </span>
                <span class="toolbar-note">"Select part of the query to run only that part."</span>
            </div>
        </section>
    }
}
