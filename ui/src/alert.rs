use leptos::prelude::*;

use crate::icon::{Glyph, Icon};

/// Says what went wrong, with the server's message underneath.
#[component]
pub fn Alert(
    #[prop(into)] title: String,
    message: String,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    view! {
        <div class="alert" role="alert">
            <Icon glyph=Glyph::Alert/>
            <div class="alert-body">
                <strong>{title}</strong>
                <p>{message}</p>
                {children.map(|children| children())}
            </div>
        </div>
    }
}
