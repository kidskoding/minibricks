use leptos::html::Input;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::app::{Session, State};
use crate::icon::Brand;
use crate::storage;

#[component]
pub fn SignIn() -> impl IntoView {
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
        storage::set(storage::TOKEN, &value);
        busy.set(true);
        spawn_local(async move {
            let result = state.load_tree().await;
            busy.set(false);
            match result {
                Ok(()) => {
                    state.notice.set(None);
                    state.session.set(Session::SignedIn);
                }
                Err(error) => {
                    storage::remove(storage::TOKEN);
                    state.notice.set(Some(match error {
                        api::Error::Unauthorized => "That token isn't valid.".into(),
                        api::Error::Failed(message) => message,
                    }));
                    if let Some(input) = input.get_untracked() {
                        let _ = input.focus();
                    }
                }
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
