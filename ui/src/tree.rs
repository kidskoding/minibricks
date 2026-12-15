//! The sidebar's catalog, schema and table tree.

use std::collections::HashSet;

use leptos::prelude::*;
use leptos::task::spawn_local;
use web_sys::HtmlDetailsElement;

use crate::api::{self, ResultSet};
use crate::app::State;
use crate::icon::{Glyph, Icon};
use crate::types;

pub const QUERY: &str = "
    SELECT catalog_name, schema_name FROM information_schema.schemata
    WHERE schema_name <> 'information_schema'
    ORDER BY catalog_name, schema_name;
    SELECT table_catalog, table_schema, table_name FROM information_schema.tables
    WHERE table_schema <> 'information_schema'
    ORDER BY table_catalog, table_schema, table_name";

pub enum TreeData {
    Loaded(Vec<Catalog>),
    Failed(String),
}

impl TreeData {
    /// True once the tree has loaded and holds no tables at all.
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Loaded(catalogs) => catalogs.iter().all(|catalog| {
                catalog
                    .schemas
                    .iter()
                    .all(|schema| schema.tables.is_empty())
            }),
            Self::Failed(_) => false,
        }
    }
}

pub struct Catalog {
    name: String,
    schemas: Vec<Schema>,
}

struct Schema {
    name: String,
    tables: Vec<String>,
}

/// Builds the tree from the two result sets of [`QUERY`], which are sorted.
pub fn catalogs(schemas: &ResultSet, tables: &ResultSet) -> Vec<Catalog> {
    let text = |row: &[serde_json::Value], i: usize| row[i].as_str().unwrap_or_default().to_owned();
    let mut catalogs: Vec<Catalog> = Vec::new();
    for row in &schemas.rows {
        let (catalog, schema) = (text(row, 0), text(row, 1));
        if catalogs.last().is_none_or(|last| last.name != catalog) {
            catalogs.push(Catalog {
                name: catalog,
                schemas: Vec::new(),
            });
        }
        let schemas = &mut catalogs.last_mut().unwrap().schemas;
        schemas.push(Schema {
            name: schema,
            tables: Vec::new(),
        });
    }
    for row in &tables.rows {
        let schema = catalogs
            .iter_mut()
            .find(|c| c.name == text(row, 0))
            .and_then(|c| c.schemas.iter_mut().find(|s| s.name == text(row, 1)));
        if let Some(schema) = schema {
            schema.tables.push(text(row, 2));
        }
    }
    catalogs
}

/// Quotes a name unless it's already lowercase, since SQL lowercases
/// unquoted names.
pub fn ident(name: &str) -> String {
    let plain = name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if plain {
        name.to_owned()
    } else {
        format!("\"{}\"", name.replace('"', "\"\""))
    }
}

/// The keys of the branches someone opened, kept so a refresh doesn't close
/// them. None until the first branch opens, when the defaults apply.
type Opened = RwSignal<Option<HashSet<String>>>;

#[component]
pub fn Tree() -> impl IntoView {
    let state = expect_context::<State>();
    let opened: Opened = RwSignal::new(None);
    view! {
        <div class="tree">
            {move || {
                state
                    .tree
                    .with(|tree| match tree {
                        TreeData::Failed(message) => {
                            view! { <p class="note error">{message.clone()}</p> }.into_any()
                        }
                        TreeData::Loaded(catalogs) => {
                            catalogs
                                .iter()
                                .map(|catalog| catalog_node(catalog, opened))
                                .collect_view()
                                .into_any()
                        }
                    })
            }}
        </div>
    }
}

fn catalog_node(catalog: &Catalog, opened: Opened) -> impl IntoView + use<> {
    let schemas = catalog
        .schemas
        .iter()
        .map(|schema| {
            let tables = if schema.tables.is_empty() {
                view! {
                    <p class="note">"No tables yet. Make one with " <code>"CREATE TABLE"</code> "."</p>
                }
                .into_any()
            } else {
                schema
                    .tables
                    .iter()
                    .map(|table| {
                        view! {
                            <TableNode
                                catalog=catalog.name.clone()
                                schema=schema.name.clone()
                                table=table.clone()
                                opened
                            />
                        }
                    })
                    .collect_view()
                    .into_any()
            };
            branch(
                format!("{}.{}", catalog.name, schema.name),
                &schema.name,
                Glyph::Schema,
                tables,
                opened,
            )
        })
        .collect_view();
    branch(
        catalog.name.clone(),
        &catalog.name,
        Glyph::Catalog,
        schemas.into_any(),
        opened,
    )
}

fn branch(
    key: String,
    name: &str,
    glyph: Glyph,
    children: AnyView,
    opened: Opened,
) -> impl IntoView + use<> {
    // Start with the default catalog and schema open, so new tables show up.
    let open = is_opened(opened, &key, key == "main" || key == "main.default");
    view! {
        <details open=open on:toggle=move |event| {
            remember(opened, &key, event_target(&event));
        }>
            <summary class="tree-row">
                <Icon glyph/>
                <span class="name">{name.to_owned()}</span>
            </summary>
            <div class="tree-children">{children}</div>
        </details>
    }
}

fn is_opened(opened: Opened, key: &str, default: bool) -> bool {
    opened.with_untracked(|keys| keys.as_ref().map_or(default, |keys| keys.contains(key)))
}

/// Records whether a branch is open and returns it.
fn remember(opened: Opened, key: &str, details: HtmlDetailsElement) -> bool {
    let open = details.open();
    opened.update(|keys| {
        let keys = keys.get_or_insert_default();
        if open {
            keys.insert(key.to_owned());
        } else {
            keys.remove(key);
        }
    });
    open
}

enum Columns {
    NotLoaded,
    Loading,
    Loaded(Vec<(String, String)>),
    Failed(String),
}

#[component]
fn TableNode(catalog: String, schema: String, table: String, opened: Opened) -> impl IntoView {
    let state = expect_context::<State>();
    let key = format!("{catalog}.{schema}.{table}");
    let name = [&catalog, &schema, &table]
        .map(|part| ident(part))
        .join(".");
    let columns = RwSignal::new(Columns::NotLoaded);

    let load = {
        let name = name.clone();
        move || {
            columns.set(Columns::Loading);
            let sql = format!("DESCRIBE {name}");
            spawn_local(async move {
                match api::sql(&sql).await {
                    Ok(results) => {
                        let rows = results.into_iter().flatten().next().map(|set| set.rows);
                        let text = |value: &serde_json::Value| {
                            value.as_str().unwrap_or_default().to_owned()
                        };
                        columns.set(Columns::Loaded(
                            rows.unwrap_or_default()
                                .iter()
                                .map(|row| (text(&row[0]), text(&row[1])))
                                .collect(),
                        ));
                    }
                    Err(error) => match state.failure(error) {
                        Some(message) => columns.set(Columns::Failed(message)),
                        None => columns.set(Columns::NotLoaded),
                    },
                }
            });
        }
    };
    let toggle = move |event: leptos::ev::Event| {
        let open = remember(opened, &key, event_target(&event));
        if open && columns.with_untracked(|c| matches!(c, Columns::NotLoaded)) {
            load();
        }
    };
    let open = is_opened(opened, &format!("{catalog}.{schema}.{table}"), false);
    let preview = move |_| state.preview(&name);

    view! {
        <details open=open on:toggle=toggle>
            <summary class="tree-row" title="Show columns">
                <Icon glyph=Glyph::Table/>
                <span class="name">{table}</span>
            </summary>
            <ul class="columns">
                {move || {
                    columns
                        .with(|columns| match columns {
                            Columns::NotLoaded => ().into_any(),
                            Columns::Loading => view! { <li class="note">"Loading…"</li> }.into_any(),
                            Columns::Failed(message) => {
                                view! { <li class="note error">{message.clone()}</li> }.into_any()
                            }
                            Columns::Loaded(columns) => {
                                columns
                                    .iter()
                                    .map(|(name, data_type)| {
                                        view! {
                                            <li>
                                                <span>{name.clone()}</span>
                                                <span class="type" title=data_type.clone()>{types::sql_name(data_type)}</span>
                                            </li>
                                        }
                                    })
                                    .collect_view()
                                    .into_any()
                            }
                        })
                }}
            </ul>
            <button
                class="tree-row leaf preview"
                type="button"
                on:click=preview
                disabled=move || state.running.get()
            >
                <span class="name">"Preview rows"</span>
            </button>
        </details>
    }
}
