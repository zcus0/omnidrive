//! Page dispatch: one function per tab, all sharing the same chrome.

pub mod analyze;
pub mod cluster;
pub mod dashboard;
pub mod drives;
pub mod explorer;
pub mod health;
pub mod mounts;
pub mod pools;
pub mod settings;
pub mod sync;

use crate::app::Tab;
use crate::state::App;
use crate::theme::{Palette, Space, Type};
use crate::widgets::{self, Btn, Icon};
use egui::{Align, Layout, RichText, Ui, Vec2};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    app.pump_events();
    banner(app, ui, pal);

    // Page header: title, description, and the page's own actions on the right.
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new(app.shell.tab.title())
                    .size(Type::H1)
                    .strong()
                    .color(pal.text),
            );
            ui.label(
                RichText::new(app.shell.tab.hint())
                    .size(Type::SMALL)
                    .color(pal.text_dim),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "Refresh", Btn::Quiet, Some(Icon::Refresh)).clicked() {
                app.refresh_tab(app.tab_now());
                app.refresh_all();
            }
        });
    });
    ui.add_space(Space::MD);

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match app.tab_now() {
            Tab::Dashboard => dashboard::draw(app, ui, pal),
            Tab::Drives => drives::draw(app, ui, pal),
            Tab::Explorer => explorer::draw(app, ui, pal),
            Tab::Pools => pools::draw(app, ui, pal),
            Tab::Cluster => cluster::draw(app, ui, pal),
            Tab::Mounts => mounts::draw(app, ui, pal),
            Tab::Analyze => analyze::draw(app, ui, pal),
            Tab::Sync => sync::draw(app, ui, pal),
            Tab::Health => health::draw(app, ui, pal),
            Tab::Settings => settings::draw(app, ui, pal),
        });
}

fn banner(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let Some((text, tone)) = app.banner.clone() else {
        return;
    };
    let color = pal.tone(tone);
    egui::Frame::new()
        .fill(color.gamma_multiply(0.12))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.4)))
        .corner_radius(egui::CornerRadius::same(Space::RADIUS_SM))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                Icon::Info.show(ui, 14.0, color);
                ui.label(RichText::new(text).size(Type::SMALL).color(pal.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::Close)).clicked() {
                        app.banner = None;
                    }
                });
            });
        });
    ui.add_space(Space::SM);
}

/// A row of equal-width cards.
pub fn card_row(ui: &mut Ui, count: usize, spacing: f32, mut body: impl FnMut(&mut Ui, usize)) {
    let total = ui.available_width();
    let w = (total - spacing * (count as f32 - 1.0)) / count as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = spacing;
        for i in 0..count {
            ui.allocate_ui(Vec2::new(w, 0.0), |ui| {
                ui.set_width(w);
                body(ui, i);
            });
        }
    });
}
