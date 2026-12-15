use leptos::html::{Button, Input};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::app::{Session, State};
use crate::icon::Brand;
use crate::storage;

#[component]
pub fn SignIn() -> impl IntoView {
    if is_demo() {
        view! { <EnterDemo/> }.into_any()
    } else {
        view! { <TokenSignIn/> }.into_any()
    }
}

/// The demo's build marks its page this way. Any token works there, so asking
/// for one would only get in the way.
fn is_demo() -> bool {
    document()
        .query_selector("meta[name=minibricks-demo]")
        .is_ok_and(|meta| meta.is_some())
}

/// Saves the token and loads the table tree with it, which checks it.
async fn sign_in(state: State, token: &str) -> bool {
    storage::set(storage::TOKEN, token);
    match state.load_tree().await {
        Ok(()) => {
            state.notice.set(None);
            state.session.set(Session::SignedIn);
            true
        }
        Err(error) => {
            storage::remove(storage::TOKEN);
            state.notice.set(Some(match error {
                api::Error::Unauthorized => "That token isn't valid.".into(),
                api::Error::Failed(message) => message,
            }));
            false
        }
    }
}

#[component]
fn TokenSignIn() -> impl IntoView {
    let state = expect_context::<State>();
    let token = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let input = NodeRef::<Input>::new();
    Effect::new(move |_| {
        if let Some(input) = input.get() {
            let _ = input.focus();
        }
    });

    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        let value = token.get_untracked().trim().to_owned();
        if value.is_empty() {
            state.notice.set(Some("Paste a token to sign in.".into()));
            return;
        }
        busy.set(true);
        spawn_local(async move {
            let signed_in = sign_in(state, &value).await;
            busy.set(false);
            if !signed_in && let Some(input) = input.get_untracked() {
                let _ = input.focus();
            }
        });
    };

    view! {
        <main class="sign-in">
            <form class="sign-in-card" novalidate on:submit=submit>
                <h1>
                    <Brand/>
                </h1>
                <label for="token">"API token"</label>
                <input
                    id="token"
                    type="password"
                    autocomplete="current-password"
                    spellcheck="false"
                    required
                    aria-describedby="sign-in-error"
                    aria-invalid=move || if state.notice.get().is_some() { "true" } else { "false" }
                    node_ref=input
                    bind:value=token
                />
                <p id="sign-in-error" class="field-error" role="alert">
                    {move || state.notice.get()}
                </p>
                <button class="button primary" type="submit" disabled=move || busy.get()>
                    "Sign in"
                </button>
                <p class="hint">
                    "Make a token on the server with " <code>"minibricks token create <name>"</code> "."
                </p>
            </form>
        </main>
    }
}

#[component]
fn EnterDemo() -> impl IntoView {
    let state = expect_context::<State>();
    let busy = RwSignal::new(false);
    let button = NodeRef::<Button>::new();
    Effect::new(move |_| {
        if let Some(button) = button.get() {
            let _ = button.focus();
        }
    });

    let enter = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        busy.set(true);
        spawn_local(async move {
            sign_in(state, "demo").await;
            busy.set(false);
        });
    };

    view! {
        <main class="sign-in">
            <form class="sign-in-card" on:submit=enter>
                <h1>
                    <Brand/>
                </h1>
                <p class="sign-in-lead">
                    "Look around the web UI with sample tables and jobs. Changes to jobs are turned off."
                </p>
                <p class="field-error" role="alert">
                    {move || state.notice.get()}
                </p>
                <button
                    class="button primary"
                    type="submit"
                    disabled=move || busy.get()
                    node_ref=button
                >
                    "Enter demo"
                </button>
            </form>
        </main>
    }
}
