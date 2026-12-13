//! The native desktop application: pure Rust, egui, no web view and no npm.
//!
//! `theme` and `widgets` are the design system; `state` and `app` are the shell;
//! `pages` holds one module per screen; `dialogs` holds every modal.

pub mod app;
pub mod dialogs;
pub mod pages;
pub mod service_job;
pub mod state;
pub mod theme;
pub mod widgets;

pub use app::{Shell, Tab};
pub use state::App;
pub use theme::{Palette, Tone};
pub use widgets::Icon;
