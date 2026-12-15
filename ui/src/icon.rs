//! Icons, drawn on a 16px grid with a 1.4px stroke.

use leptos::prelude::*;

#[derive(Clone, Copy)]
pub enum Glyph {
    Catalog,
    Schema,
    Table,
    Play,
    Refresh,
    SignOut,
    Query,
    Clock,
    Plus,
    Pause,
    Trash,
    Alert,
}

#[component]
pub fn Icon(glyph: Glyph) -> impl IntoView {
    let shapes = match glyph {
        Glyph::Catalog => view! {
            <ellipse cx="8" cy="3.5" rx="5.5" ry="2"/>
            <path d="M2.5 3.5v9c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2v-9M2.5 8c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2"/>
        }
        .into_any(),
        Glyph::Schema => view! {
            <path d="M1.5 4.5v8a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-6.5a1 1 0 0 0-1-1H8L6.5 3h-4a1 1 0 0 0-1 1.5z"/>
        }
        .into_any(),
        Glyph::Table => view! {
            <rect x="1.5" y="2.5" width="13" height="11" rx="1.5"/>
            <path d="M1.5 6.5h13M6 6.5v7"/>
        }
        .into_any(),
        Glyph::Play => view! {
            <path class="solid" d="M4.5 2.8v10.4a.6.6 0 0 0 .9.5l8.2-5.2a.6.6 0 0 0 0-1L5.4 2.3a.6.6 0 0 0-.9.5z"/>
        }
        .into_any(),
        Glyph::Refresh => view! { <path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9M13.5 2v3.5H10"/> }.into_any(),
        Glyph::SignOut => view! {
            <path d="M6 2.5H3.5a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1H6M10.5 11 13.5 8l-3-3M13.5 8H6"/>
        }
        .into_any(),
        Glyph::Query => view! { <path d="M5 4.5 1.5 8 5 11.5M11 4.5 14.5 8 11 11.5"/> }.into_any(),
        Glyph::Clock => view! {
            <circle cx="8" cy="8" r="6.5"/>
            <path d="M8 4.5V8l2.5 1.5"/>
        }
        .into_any(),
        Glyph::Plus => view! { <path d="M8 3v10M3 8h10"/> }.into_any(),
        Glyph::Pause => view! { <path d="M5.5 3.5v9M10.5 3.5v9"/> }.into_any(),
        Glyph::Trash => view! {
            <path d="M2.5 4h11M6 4V2.5h4V4M4 4l.7 9a1 1 0 0 0 1 .9h4.6a1 1 0 0 0 1-.9L12 4"/>
        }
        .into_any(),
        Glyph::Alert => view! {
            <circle cx="8" cy="8" r="6.5"/>
            <path d="M8 4.75V8.5"/>
            <circle class="solid" cx="8" cy="11.1" r=".85"/>
        }
        .into_any(),
    };
    view! {
        <svg class="icon" viewBox="0 0 16 16" aria-hidden="true">
            {shapes}
        </svg>
    }
}

#[component]
pub fn Brand() -> impl IntoView {
    view! {
        <span class="brand">
            <svg class="logo" viewBox="0 0 24 24" aria-hidden="true">
                <rect x="2" y="4" width="9" height="7" rx="1.5"/>
                <rect x="13" y="4" width="9" height="7" rx="1.5"/>
                <rect x="7.5" y="13" width="9" height="7" rx="1.5"/>
            </svg>
            "minibricks"
        </span>
    }
}
