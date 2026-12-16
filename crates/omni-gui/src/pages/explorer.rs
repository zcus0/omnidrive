//! Explorer: two panes, each on any backend, with real transfer actions.

use crate::state::{App, Load};
use crate::theme::{self, Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Icon};
use egui::{Align, Layout, RichText, Sense, Stroke, Ui, Vec2};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let height = (ui.available_height() - 8.0).max(240.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = Space::SM;
        let half = (ui.available_width() - Space::MD) * 0.5;
        ui.allocate_ui(Vec2::new(half, height), |ui| {
            ui.set_width(half);
            pane(app, ui, pal, true, height);
        });
        ui.allocate_ui(Vec2::new(half, height), |ui| {
            ui.set_width(half);
            pane(app, ui, pal, false, height);
        });
    });
}

fn pane(app: &mut App, ui: &mut Ui, pal: &Palette, left: bool, height: f32) {
    let active = (left && !app.active_pane) || (!left && app.active_pane);
    egui::Frame::new()
        .fill(pal.panel)
        .stroke(Stroke::new(
            1.0,
            if active { pal.accent.gamma_multiply(0.6) } else { pal.border },
        ))
        .corner_radius(egui::CornerRadius::same(Space::RADIUS))
        .inner_margin(egui::Margin::same(0))
        .show(ui, |ui| {
            ui.set_height(height);
            header(app, ui, pal, left);
            toolbar(app, ui, pal, left);
            breadcrumb(app, ui, pal, left);
            ui.separator();
            list(app, ui, pal, left, height - 130.0);
            footer(app, ui, pal, left);
        });
}

fn header(app: &mut App, ui: &mut Ui, pal: &Palette, left: bool) {
    let (backend, kind) = {
        let p = if left { &app.left } else { &app.right };
        let kind = app
            .backends
            .iter()
            .find(|b| b.id == p.backend)
            .map(|b| b.kind)
            .unwrap_or(omni_vfs::BackendKind::Local);
        (p.backend.clone(), kind)
    };
    let options = app.backend_options();
    ui.horizontal(|ui| {
        ui.add_space(Space::SM);
        let mut chosen = backend.clone();
        egui::ComboBox::from_id_salt(if left { "l-pane" } else { "r-pane" })
            .selected_text(
                options
                    .iter()
                    .find(|(id, _)| *id == backend)
                    .map(|(_, n)| n.clone())
                    .unwrap_or_else(|| "Pick a backend".into()),
            )
            .width(ui.available_width() - 90.0)
            .show_ui(ui, |ui| {
                for (id, name) in &options {
                    let k = app
                        .backends
                        .iter()
                        .find(|b| &b.id == id)
                        .map(|b| b.kind)
                        .unwrap_or(omni_vfs::BackendKind::Local);
                    ui.horizontal(|ui| {
                        Icon::Cloud.show(ui, 12.0, theme::kind_color(pal, k));
                        ui.selectable_value(&mut chosen, id.clone(), name);
                    });
                }
            });
        if chosen != backend {
            let pane = if left { &mut app.left } else { &mut app.right };
            pane.backend = chosen;
            pane.path.clear();
            pane.selected.clear();
            app.load_pane(left);
        }
        let _ = kind;
    });
}

fn toolbar(app: &mut App, ui: &mut Ui, pal: &Palette, left: bool) {
    ui.horizontal_centered(|ui| {
        ui.add_space(Space::SM);
        if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::ChevronLeft)).clicked() {
            app.pane_up(left);
        }
        if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::Refresh)).clicked() {
            app.load_pane(left);
        }
        let filter = {
            let p = if left { &app.left } else { &app.right };
            p.filter.clone()
        };
        let mut f = filter;
        ui.add(
            egui::TextEdit::singleline(&mut f)
                .hint_text("Filter")
                .desired_width(110.0),
        );
        {
            let p = if left { &mut app.left } else { &mut app.right };
            p.filter = f;
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(Space::SM);
            let n = {
                let p = if left { &app.left } else { &app.right };
                p.selected.len()
            };
            if n > 0
                && widgets::button(ui, pal, &format!("Delete ({n})"), Btn::Danger, Some(Icon::Trash))
                    .clicked()
                {
                    let paths = {
                        let p = if left { &app.left } else { &app.right };
                        p.selected.clone()
                    };
                    app.dialog = crate::state::Dialog::Confirm(crate::state::ConfirmState {
                        title: format!("Delete {n} item(s)?"),
                        body: "This cannot be undone.".into(),
                        danger: true,
                        command: None,
                    });
                    app.pending_delete = Some((left, paths));
                }
            let other = if left { &app.right } else { &app.left };
            let can_transfer = !other.backend.is_empty();
            ui.add_enabled_ui(can_transfer, |ui| {
                if widgets::button(ui, pal, "Copy →", Btn::Quiet, Some(Icon::Copy)).clicked() {
                    transfer(app, left, false);
                }
                if widgets::button(ui, pal, "Move →", Btn::Quiet, Some(Icon::Move)).clicked() {
                    transfer(app, left, true);
                }
            });
        });
    });
}

fn breadcrumb(app: &mut App, ui: &mut Ui, pal: &Palette, left: bool) {
    let path = {
        let p = if left { &app.left } else { &app.right };
        p.path.clone()
    };
    ui.horizontal_centered(|ui| {
        ui.add_space(Space::SM);
        if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::Home)).clicked() {
            app.navigate(left, String::new());
        }
        let mut acc = String::new();
        let mut target = None;
        if !path.is_empty() {
            Icon::ChevronRight.show(ui, 10.0, pal.text_faint);
            for seg in path.split('/') {
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(seg);
                let here = acc.clone();
                let name = omni_core::fmt::middle_truncate(seg, 18);
                if ui
                    .add(egui::Button::new(
                        RichText::new(name).size(Type::SMALL).color(pal.text_dim),
                    ).frame(false))
                    .clicked()
                {
                    target = Some(here);
                }
                Icon::ChevronRight.show(ui, 8.0, pal.text_faint);
            }
        }
        if let Some(t) = target {
            app.navigate(left, t);
        }
    });
}

fn list(app: &mut App, ui: &mut Ui, pal: &Palette, left: bool, height: f32) {
    let (load, error) = {
        let p = if left { &app.left } else { &app.right };
        (p.load, p.error.clone())
    };
    if load == Load::Busy {
        ui.add_space(Space::LG);
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(18.0).color(pal.accent));
        });
        return;
    }
    if let Some(e) = error {
        ui.add_space(Space::MD);
        ui.vertical_centered(|ui| {
            Icon::Error.show(ui, 24.0, pal.err);
            ui.label(
                RichText::new(omni_core::fmt::middle_truncate(&e, 70))
                    .size(Type::SMALL)
                    .color(pal.err),
            );
        });
        return;
    }

    let rows = {
        let p = if left { &app.left } else { &app.right };
        p.visible()
            .into_iter()
            .cloned()
            .collect::<Vec<omni_server::dto::EntryDto>>()
    };
    if rows.is_empty() {
        widgets::empty(ui, pal, Icon::Folder, "Empty folder", "Nothing to show here");
        return;
    }

    egui::ScrollArea::vertical()
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut navigate_to = None;
            for e in &rows {
                let selected = {
                    let p = if left { &app.left } else { &app.right };
                    p.selected.contains(&e.path)
                };
                let row = entry_row(ui, pal, e, selected);
                if row.clicked() {
                    let pane = if left { &mut app.left } else { &mut app.right };
                    if ui.input(|i| i.modifiers.command) {
                        if let Some(i) = pane.selected.iter().position(|p| p == &e.path) {
                            pane.selected.remove(i);
                        } else {
                            pane.selected.push(e.path.clone());
                        }
                    } else {
                        pane.selected = vec![e.path.clone()];
                    }
                }
                if row.double_clicked() {
                    if e.is_dir {
                        navigate_to = Some(e.path.clone());
                    } else {
                        // Double-clicking a file selects it and hints the copy.
                        let pane = if left { &mut app.left } else { &mut app.right };
                        pane.selected = vec![e.path.clone()];
                        app.toast(ui.input(|i| i.time), Tone::Info, format!("{} selected", e.name));
                    }
                }
            }
            if let Some(p) = navigate_to {
                app.navigate(left, p);
            }
        });
}

fn entry_row(
    ui: &mut Ui,
    pal: &Palette,
    e: &omni_server::dto::EntryDto,
    selected: bool,
) -> egui::Response {
    let h = Space::ROW_H;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), h),
        Sense::click(),
    );
    if selected {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, pal.accent.gamma_multiply(0.18));
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, pal.bg_raised);
    }

    let icon_color = if e.is_dir {
        pal.accent
    } else {
        theme::ext_color(pal, &e.ext)
    };
    let icon = if e.is_dir { Icon::Folder } else { Icon::File };
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(8.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    icon.show(&mut child, 14.0, icon_color);
    child.add_space(6.0);
    child.label(
        RichText::new(&e.name)
            .size(Type::SMALL)
            .color(if e.is_dir { pal.text } else { pal.text_dim }),
    );
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if !e.is_dir {
            ui.label(
                RichText::new(omni_core::fmt::bytes(e.size))
                    .size(Type::TINY)
                    .color(pal.text_faint),
            );
            ui.add_space(Space::SM);
        }
        if e.modified > 0 {
            ui.label(
                RichText::new(omni_core::fmt::when(
                    e.modified,
                    omni_core::paths::now_unix(),
                ))
                .size(Type::TINY)
                .color(pal.text_faint),
            );
        }
    });
    if resp.hovered() {
        ui.ctx().set_cursor_icon(if e.is_dir {
            egui::CursorIcon::PointingHand
        } else {
            egui::CursorIcon::Default
        });
    }
    resp
}

fn footer(app: &mut App, ui: &mut Ui, pal: &Palette, left: bool) {
    let (n, bytes, total) = {
        let p = if left { &app.left } else { &app.right };
        (p.selected.len(), p.selected_size(), p.listing.entries.len())
    };
    let mut footer = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_size(
                ui.cursor().min,
                Vec2::new(ui.available_width(), 24.0),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    footer.add_space(Space::SM);
    footer.label(
        RichText::new(if n == 0 {
            format!("{total} items")
        } else {
            format!("{n} of {total} selected · {}", omni_core::fmt::bytes(bytes))
        })
        .size(Type::TINY)
        .color(pal.text_faint),
    );
}

/// Copy or move the selected items from one pane to the other.
fn transfer(app: &mut App, from_left: bool, move_it: bool) {
    let (src, dst_path) = {
        let src = if from_left { &app.left } else { &app.right };
        let dst = if from_left { &app.right } else { &app.left };
        (src.clone(), dst.path.clone())
    };
    let dst_backend = (if from_left { &app.right } else { &app.left }).backend.clone();
    if src.selected.is_empty() {
        app.banner = Some(("Select something to transfer first".into(), Tone::Warn));
        return;
    }
    let entries: Vec<omni_server::dto::EntryDto> = src
        .listing
        .entries
        .iter()
        .filter(|e| src.selected.contains(&e.path))
        .cloned()
        .collect();
    let total: u64 = entries.iter().map(|e| e.size).sum();
    let label = format!(
        "{} {} item(s) · {}",
        if move_it { "Moving" } else { "Copying" },
        entries.len(),
        omni_core::fmt::bytes(total)
    );
    crate::service_job::spawn_copy(
        &app.svc,
        app.bus.clone(),
        crate::service_job::CopyRequest {
            src_backend: src.backend.clone(),
            dst_backend,
            dst_dir: dst_path,
            entries,
            move_after: move_it,
            label,
        },
    );
    app.toast(
        0.0,
        Tone::Info,
        if move_it { "Move started" } else { "Copy started" },
    );
}
