#![warn(clippy::all)]

mod app;
mod backend;
mod diff_view;
mod draft_editor;
#[cfg(test)]
mod fixtures;
mod markdown;
mod model;
mod review_session;
mod typography;

fn main() -> iced::Result {
    app::run()
}
