//! Dashboard: one screen that answers "how much space do I have, what is
//! running, and is anything wrong".

use crate::app::Tab;
use crate::pages::card_row;
use crate::state::{App, Load};
use crate::theme::{Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Card, Icon};
use egui::{Align, Layout, RichText, Sense, Stroke, Ui, Vec2};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    if app.dash_load == Load::Busy && app.dashboard.backends_total == 0 {
        skeleton(ui, pal);
        return;
    }

    let d = app.dashboard.clone();

    // ---- headline numbers ----
    card_row(ui, 4, Space::MD, |ui, i| {
        let (label, value, sub, tone) = match i {
            0 => (
                "TOTAL CAPACITY",
                omni_core::fmt::bytes(d.total_bytes),
                format!("{} free", omni_core::fmt::bytes(d.free_bytes)),
                Tone::Neutral,
            ),
            1 => (
                "USED",
                omni_core::fmt::bytes(d.used_bytes),
                format!(
                    "{:.0}% of capacity",
                    if d.total_bytes > 0 {
                        d.used_bytes as f64 / d.total_bytes as f64 * 100.0
                    } else {
                        0.0
                    }
                ),
                Tone::Accent,
            ),
            2 => (
                "BACKENDS",
                format!("{}/{}", d.backends_online, d.backends_total),
                format!(
                    "{} pools · {} clusters",
                    d.pool_count, d.cluster_count
                ),
                if d.backends_online == d.backends_total && d.backends_total > 0 {
                    Tone::Ok
                } else {
                    Tone::Warn
                },
            ),
            _ => (
                "RECLAIMABLE",
                omni_core::fmt::bytes(d.dup_reclaimable),
                format!("{} degraded files", d.degraded_files),
                if d.dup_reclaimable > 0 {
                    Tone::Info
                } else {
                    Tone::Neutral
                },
            ),
        };
        Card::new().show(ui, pal, |ui| {
            ui.label(
                RichText::new(label)
                    .size(Type::TINY)
                    .color(pal.text_faint)
                    .strong(),
            );
            ui.add_space(2.0);
            ui.label(RichText::new(value).size(24.0).strong().color(pal.text));
            ui.add_space(1.0);
            ui.label(
                RichText::new(sub)
                    .size(Type::TINY)
                    .color(pal.tone(tone)),
            );
        });
    });

    ui.add_space(Space::MD);

    // ---- capacity bar + alerts ----
    crate::pages::two_up(ui, 340.0, Space::MD, |ui, left| {
        if left {
            capacity_card(app, ui, pal, &d);
        } else {
            alerts_card(app, ui, pal, &d);
        }
    });

    ui.add_space(Space::MD);

    // ---- activity + recent ----
    crate::pages::two_up(ui, 340.0, Space::MD, |ui, left| {
        if left {
            activity_card(ui, pal, &d);
        } else {
            recent_card(app, ui, pal, &d);
        }
    });

    ui.add_space(Space::MD);

    // ---- quick actions ----
    Card::new()
        .title("Quick actions")
        .icon(Icon::Play)
        .show(ui, pal, |ui| {
            ui.horizontal_wrapped(|ui| {
                if widgets::button(ui, pal, "Add a backend", Btn::Primary, Some(Icon::Plus)).clicked()
                {
                    app.dialog = crate::state::Dialog::AddBackend(Default::default());
                }
                if widgets::button(ui, pal, "Create a pool", Btn::Quiet, Some(Icon::Pool)).clicked() {
                    app.go(Tab::Pools);
                    app.dialog = crate::state::Dialog::CreatePool(Default::default());
                }
                if widgets::button(ui, pal, "Mount a folder", Btn::Quiet, Some(Icon::Mount)).clicked()
                {
                    app.go(Tab::Mounts);
                }
                if widgets::button(ui, pal, "Analyze usage", Btn::Quiet, Some(Icon::Chart)).clicked()
                {
                    app.go(Tab::Analyze);
                    app.run_analysis();
                }
                if widgets::button(ui, pal, "New sync job", Btn::Quiet, Some(Icon::Sync)).clicked() {
                    app.go(Tab::Sync);
                }
            });
        });
}

fn skeleton(ui: &mut Ui, pal: &Palette) {
    card_row(ui, 4, Space::MD, |ui, _| {
        Card::new().show(ui, pal, |ui| {
            ui.add(egui::Spinner::new().size(18.0).color(pal.accent));
            ui.label(
                RichText::new("loading")
                    .size(Type::TINY)
                    .color(pal.text_faint),
            );
        });
    });
}

fn capacity_card(app: &App, ui: &mut Ui, pal: &Palette, d: &omni_server::dto::DashboardDto) {
    Card::new()
        .title("Capacity by backend")
        .icon(Icon::Database)
        .show(ui, pal, |ui| {
            if app.backends.is_empty() {
                widgets::empty(
                    ui,
                    pal,
                    Icon::Cloud,
                    "No backends yet",
                    "Add a cloud account, a server or a local folder",
                );
                return;
            }
            for b in &app.backends {
                ui.horizontal(|ui| {
                    let color = if b.online {
                        crate::theme::kind_color(pal, b.kind)
                    } else {
                        pal.err
                    };
                    Icon::Cloud.show(ui, 13.0, color);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(omni_core::fmt::middle_truncate(&b.name, 26))
                            .size(Type::SMALL)
                            .color(pal.text),
                    );
                    if !b.online {
                        widgets::badge(ui, pal, "offline", Tone::Err);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        match b.space {
                            Some(s) if s.total > 0 => ui.label(
                                RichText::new(format!(
                                    "{} / {}",
                                    omni_core::fmt::bytes(s.used),
                                    omni_core::fmt::bytes(s.total)
                                ))
                                .size(Type::TINY)
                                .color(pal.text_dim),
                            ),
                            _ => ui.label(
                                RichText::new("—")
                                    .size(Type::TINY)
                                    .color(pal.text_faint),
                            ),
                        };
                    });
                });
                let frac = b
                    .space
                    .map(|s| {
                        if s.total > 0 {
                            s.used as f32 / s.total as f32
                        } else {
                            0.0
                        }
                    })
                    .unwrap_or(0.0);
                let tone = if frac > 0.92 {
                    Tone::Err
                } else if frac > 0.8 {
                    Tone::Warn
                } else {
                    Tone::Accent
                };
                widgets::usage_bar(ui, pal, frac, tone, 5.0);
                ui.add_space(5.0);
            }
            let _ = d;
        });
}

fn alerts_card(app: &mut App, ui: &mut Ui, pal: &Palette, d: &omni_server::dto::DashboardDto) {
    Card::new()
        .title("Needs attention")
        .icon(Icon::Warn)
        .show(ui, pal, |ui| {
            if d.alerts.is_empty() {
                widgets::empty(ui, pal, Icon::Check, "All clear", "Nothing needs your attention");
                return;
            }
            for a in &d.alerts {
                let tone = match a.tone.as_str() {
                    "err" => Tone::Err,
                    "warn" => Tone::Warn,
                    "ok" => Tone::Ok,
                    _ => Tone::Info,
                };
                let color = pal.tone(tone);
                let (rect, resp) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 42.0),
                    Sense::click(),
                );
                if resp.hovered() {
                    ui.painter().rect_filled(
                        rect,
                        egui::CornerRadius::same(Space::RADIUS_SM),
                        pal.bg_sunken,
                    );
                }
                let mut bar = rect;
                bar.set_width(2.5);
                ui.painter().rect_filled(bar, egui::CornerRadius::same(1), color);
                ui.painter().text(
                    rect.min + Vec2::new(10.0, 8.0),
                    egui::Align2::LEFT_TOP,
                    &a.title,
                    egui::FontId::proportional(Type::SMALL),
                    pal.text,
                );
                ui.painter().text(
                    rect.min + Vec2::new(10.0, 24.0),
                    egui::Align2::LEFT_TOP,
                    omni_core::fmt::middle_truncate(&a.detail, 64),
                    egui::FontId::proportional(Type::TINY),
                    pal.text_faint,
                );
                if let Some(action) = &a.action {
                    ui.painter().text(
                        egui::pos2(rect.right() - 10.0, rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        action,
                        egui::FontId::proportional(Type::TINY),
                        color,
                    );
                }
                if resp.clicked()
                    && a.action.as_deref() == Some("Open") {
                        app.go(Tab::Health);
                    }
                ui.add_space(2.0);
            }
        });
}

fn activity_card(ui: &mut Ui, pal: &Palette, d: &omni_server::dto::DashboardDto) {
    Card::new()
        .title("Throughput (last 24h)")
        .icon(Icon::Chart)
        .show(ui, pal, |ui| {
            if d.activity.is_empty() {
                widgets::empty(
                    ui,
                    pal,
                    Icon::Chart,
                    "No transfers yet",
                    "Throughput appears here once you move files",
                );
                return;
            }
            sparkline(ui, pal, &d.activity, 110.0);
        });
}

/// A filled area chart of bytes per bucket.
fn sparkline(ui: &mut Ui, pal: &Palette, points: &[omni_server::dto::ActivityDto], height: f32) {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    let painter = ui.painter_at(rect);
    let max = points.iter().map(|p| p.bytes).max().unwrap_or(1).max(1);
    let n = points.len().max(1);
    let step = rect.width() / (n.saturating_sub(1).max(1) as f32);

    // horizontal grid
    for i in 0..=3 {
        let y = rect.top() + rect.height() * (i as f32 / 3.0);
        painter.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            Stroke::new(1.0, pal.border.gamma_multiply(0.6)),
        );
    }

    let mut line = Vec::new();
    let mut area = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let x = rect.left() + step * i as f32;
        let y = rect.bottom() - rect.height() * (p.bytes as f32 / max as f32);
        line.push(egui::pos2(x, y));
        area.push(egui::pos2(x, y));
    }
    if area.len() > 1 {
        area.push(egui::pos2(rect.right(), rect.bottom()));
        area.push(egui::pos2(rect.left(), rect.bottom()));
        painter.add(egui::Shape::convex_polygon(
            area,
            pal.accent.gamma_multiply(0.18),
            Stroke::NONE,
        ));
        painter.add(egui::Shape::line(line.clone(), Stroke::new(1.6, pal.accent)));
        // last point marker
        if let Some(last) = line.last() {
            painter.circle_filled(*last, 3.0, pal.accent);
        }
    }

    if resp.hovered() {
        if let Some(pos) = ui.ctx().pointer_latest_pos() {
            if rect.contains(pos) {
                let idx = (((pos.x - rect.left()) / step).round() as usize).min(n - 1);
                if let Some(p) = points.get(idx) {
                    widgets::badge(
                        ui,
                        pal,
                        &omni_core::fmt::bytes(p.bytes),
                        Tone::Accent,
                    );
                }
            }
        }
    }
}

fn recent_card(app: &mut App, ui: &mut Ui, pal: &Palette, d: &omni_server::dto::DashboardDto) {
    Card::new()
        .title("Recently opened")
        .icon(Icon::Clock)
        .show(ui, pal, |ui| {
            if d.recent.is_empty() {
                widgets::empty(
                    ui,
                    pal,
                    Icon::Folder,
                    "Nothing yet",
                    "Folders you browse appear here",
                );
                return;
            }
            let mut jump = None;
            for r in d.recent.iter().take(6) {
                let resp = ui
                    .horizontal(|ui| {
                        let color = pal.info;
                        Icon::Folder.show(ui, 13.0, color);
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(omni_core::fmt::middle_truncate(&r.path, 34))
                                    .size(Type::SMALL)
                                    .color(pal.text),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    r.backend_name,
                                    omni_core::fmt::when(
                                        r.at,
                                        omni_core::paths::now_unix()
                                    )
                                ))
                                .size(Type::TINY)
                                .color(pal.text_faint),
                            );
                        });
                    })
                    .response;
                if resp.interact(Sense::click()).clicked() {
                    jump = Some((r.backend.clone(), r.path.clone()));
                }
                ui.add_space(3.0);
            }
            if let Some((b, p)) = jump {
                app.left = crate::state::Pane::new(b);
                app.left.path = p;
                app.go(Tab::Explorer);
                app.load_pane(true);
            }
        });
}
