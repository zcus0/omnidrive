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
    app.pump_updates();
    banner(app, ui, pal);
    header(app, ui, pal);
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

/// Title and description on the left, page actions on the right.
///
/// The text block gets a bounded width. Without it a long hint pushes the
/// right-hand buttons past the edge of the row and they draw over the title.
fn header(app: &mut App, ui: &mut Ui, pal: &Palette) {
    ui.horizontal(|ui| {
        // Leave room for the Refresh button on the far right.
        let reserve = 130.0;
        let text_w = (ui.available_width() - reserve).max(200.0);
        ui.allocate_ui(Vec2::new(text_w, 0.0), |ui| {
            ui.set_width(text_w);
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
        });

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "Refresh", Btn::Quiet, Some(Icon::Refresh)).clicked() {
                app.refresh_tab(app.tab_now());
                app.refresh_all();
            }
        });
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
            ui.horizontal_centered(|ui| {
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

/// Two panels side by side, stacking when the window is too narrow for both.
///
/// `min_w` is the narrowest a panel may get; below it the pair goes vertical
/// instead of overlapping.
pub fn two_up(
    ui: &mut Ui,
    min_w: f32,
    spacing: f32,
    mut body: impl FnMut(&mut Ui, bool),
) {
    let total = ui.available_width();
    if total >= min_w * 2.0 + spacing {
        ui.columns(2, |cols| {
            body(&mut cols[0], true);
            body(&mut cols[1], false);
        });
    } else {
        body(ui, true);
        ui.add_space(spacing);
        body(ui, false);
    }
}

/// Lay `count` equal-width cells across as many columns as fit, wrapping onto
/// extra rows instead of squeezing them until the content overlaps.
///
/// `min_w` is the narrowest a cell may get before a column is dropped.
pub fn grid(
    ui: &mut Ui,
    count: usize,
    min_w: f32,
    spacing: f32,
    mut body: impl FnMut(&mut Ui, usize),
) {
    if count == 0 {
        return;
    }
    let total = ui.available_width();
    let by_width = ((total + spacing) / (min_w + spacing)).floor().max(1.0) as usize;
    let cols = by_width.min(count);
    let w = (total - spacing * (cols as f32 - 1.0)) / cols as f32;

    let mut i = 0usize;
    while i < count {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for _ in 0..cols {
                if i >= count {
                    break;
                }
                // A zero height here would leave the cell with no vertical
                // room and its content would never be drawn.
                ui.allocate_ui_with_layout(
                    Vec2::new(w, ui.spacing().interact_size.y * 4.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(w);
                        body(ui, i);
                    },
                );
                i += 1;
            }
        });
    }
}

/// A row of equal-width cards. Wraps when the window gets narrow.
pub fn card_row(ui: &mut Ui, count: usize, spacing: f32, body: impl FnMut(&mut Ui, usize)) {
    // 190px is the narrowest a headline card can get before its value and label
    // start crowding each other.
    grid(ui, count, 190.0, spacing, body);
}
