mod alert;
mod api;
mod app;
mod cron;
mod demo;
mod editor;
mod icon;
mod jobs;
mod results;
mod sign_in;
mod sql;
mod storage;
mod tree;
mod types;

fn main() {
    leptos::mount::mount_to_body(app::App);
}
