//! The analyzer: what is using your space, and what is duplicated.
//!
//! Reads metadata only — a scan never downloads a file body.

use crate::state::{App, Dialog, Load};
use crate::theme::{self, Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Card, Icon};
use egui::{Align, Layout, RichText, Sense, Stroke, Ui, Vec2};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    // Scan controls.
    Card::new().show(ui, pal, |ui| {
        ui.horizontal(|ui| {
            let options = app.backend_options();
            let mut backend = app.analyze_backend.clone();
            let label = options
                .iter()
                .find(|(id, _)| id == &backend)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| "pick a backend".into());
            egui::ComboBox::from_id_salt("analyze-backend")
                .selected_text(label)
                .width(180.0)
                .show_ui(ui, |ui| {
                    for (id, name) in &options {
                        ui.selectable_value(&mut backend, id.clone(), name);
                    }
                });
            app.analyze_backend = backend;

            ui.add(
                egui::TextEdit::singleline(&mut app.analyze_path)
                    .hint_text("folder (blank = whole backend)")
                    .desired_width(240.0),
            );

            let busy = app.analyze_load == Load::Busy;
            ui.add_enabled_ui(!busy, |ui| {
                if widgets::button(ui, pal, "Scan", Btn::Primary, Some(Icon::Search)).clicked() {
                    app.run_analysis();
                }
            });
            if busy {
                ui.add(egui::Spinner::new().size(15.0).color(pal.accent));
                ui.label(
                    RichText::new("counting files…")
                        .size(Type::TINY)
                        .color(pal.text_dim),
                );
            }
        });
        ui.label(
            RichText::new(
                "A scan reads names, sizes and dates only. Nothing is downloaded.",
            )
            .size(Type::TINY)
            .color(pal.text_faint),
        );
    });
    ui.add_space(Space::MD);

    let Some(a) = app.analysis.clone() else {
        Card::new().show(ui, pal, |ui| {
            widgets::empty(
                ui,
                pal,
                Icon::Chart,
                "No scan yet",
                "Pick a backend and scan it to see what is using your space.",
            );
        });
        return;
    };

    // Headline figures.
    crate::pages::grid(ui, 4, 150.0, Space::MD, |ui, i| {
        let (label, value, tone) = match i {
            0 => (
                "TOTAL",
                omni_core::fmt::bytes(a.total_bytes),
                Tone::Accent,
            ),
            1 => (
                "FILES",
                omni_core::fmt::count(a.file_count),
                Tone::Neutral,
            ),
            2 => (
                "DUPLICATE WASTE",
                omni_core::fmt::bytes(a.duplicates.reclaimable),
                if a.duplicates.reclaimable > 0 { Tone::Warn } else { Tone::Ok },
            ),
            _ => (
                "SCAN TIME",
                format!("{:.1}s", a.duration_ms as f64 / 1000.0),
                Tone::Neutral,
            ),
        };
        widgets::stat(ui, pal, label, &value, tone);
    });
    
    ui.add_space(Space::MD);

    crate::pages::two_up(ui, 420.0, Space::MD, |ui, left| {
        if left {
            sunburst(app, ui, pal);
        } else {
            categories(ui, pal, &a);
        }
    });
    ui.add_space(Space::MD);

    crate::pages::two_up(ui, 340.0, Space::MD, |ui, left| {
        if left {
            years(ui, pal, &a);
        } else {
            largest(app, ui, pal, &a);
        }
    });
    ui.add_space(Space::MD);

    duplicates(app, ui, pal, &a);
}

/// The sunburst, drawn by hand from the precomputed arcs.
fn sunburst(app: &mut App, ui: &mut Ui, pal: &Palette) {
    Card::new()
        .title("Where the space goes")
        .icon(Icon::Chart)
        .show(ui, pal, |ui| {
            let nodes = app.tree.clone();
            if nodes.is_empty() || app.analysis.as_ref().map(|a| a.total_bytes).unwrap_or(0) == 0 {
                widgets::empty(ui, pal, Icon::Chart, "Nothing to show", "The scan found no files");
                return;
            }
            let size = 240.0;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), size), Sense::hover());
            let center = egui::pos2(rect.center().x, rect.center().y);
            let outer = size * 0.46;
            let inner_hole = size * 0.18;
            let painter = ui.painter_at(rect);

            // Two rings: depth 1 outside, depth 2 inside.
            let ring_for = |depth: u8| -> (f32, f32) {
                match depth {
                    1 => (inner_hole, outer),
                    2 => (inner_hole, inner_hole + (outer - inner_hole) * 0.45),
                    _ => (inner_hole, outer),
                }
            };

            let mut hovered: Option<(usize, String, u64, f32)> = None;
            for (i, n) in nodes.iter().enumerate() {
                if n.depth == 0 || n.arc_len <= 0.0 {
                    continue;
                }
                let (r0, r1) = ring_for(n.depth);
                let a0 = n.arc_start * std::f32::consts::TAU;
                let a1 = (n.arc_start + n.arc_len) * std::f32::consts::TAU;
                let color = hue_color(&n.path, n.depth == 1);

                // Approximate the arc as a triangle fan; 32 segments is smooth at
                // this size and costs nothing.
                let steps = ((n.arc_len * 128.0).ceil() as usize).clamp(3, 48);
                let mut pts = Vec::with_capacity((steps + 1) * 2);
                for k in 0..=steps {
                    let t = a0 + (a1 - a0) * (k as f32 / steps as f32);
                    pts.push(center + Vec2::new(r1 * t.cos(), r1 * t.sin()));
                }
                for k in (0..=steps).rev() {
                    let t = a0 + (a1 - a0) * (k as f32 / steps as f32);
                    pts.push(center + Vec2::new(r0 * t.cos(), r0 * t.sin()));
                }
                painter.add(egui::Shape::convex_polygon(
                    pts,
                    color,
                    Stroke::new(0.5, pal.bg),
                ));

                // Hit test by angle and radius.
                if resp.hovered() {
                    if let Some(p) = ui.ctx().pointer_latest_pos() {
                        let d = p - center;
                        let dist = d.length();
                        if dist >= r0 && dist <= r1 {
                            let mut ang = d.y.atan2(d.x);
                            if ang < 0.0 {
                                ang += std::f32::consts::TAU;
                            }
                            let turn = ang / std::f32::consts::TAU;
                            if turn >= n.arc_start && turn <= n.arc_start + n.arc_len {
                                let share = n.arc_len;
                                hovered = Some((i, n.name.clone(), n.bytes, share));
                            }
                        }
                    }
                }
            }
            // Hole in the middle with the total in it.
            painter.circle_filled(center, inner_hole, pal.bg_raised);
            let total = app.analysis.as_ref().map(|a| a.total_bytes).unwrap_or(0);
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                omni_core::fmt::bytes(total),
                egui::FontId::proportional(Type::SMALL),
                pal.text_dim,
            );

            if let Some((i, name, bytes, share)) = hovered {
                app.sunburst_hover = Some(i);
                ui.add_space(Space::XS);
                ui.horizontal(|ui| {
                    widgets::badge(ui, pal, &name, Tone::Accent);
                    ui.label(
                        RichText::new(format!(
                            "{} · {:.1}% of the total",
                            omni_core::fmt::bytes(bytes),
                            share * 100.0
                        ))
                        .size(Type::TINY)
                        .color(pal.text_dim),
                    );
                });
            }

            // Legend of the biggest top-level arcs.
            ui.add_space(Space::XS);
            ui.horizontal_wrapped(|ui| {
                let mut top: Vec<&omni_server::dto::TreeNodeDto> =
                    nodes.iter().filter(|n| n.depth == 1).collect();
                top.sort_by_key(|n| std::cmp::Reverse(n.bytes));
                for n in top.into_iter().take(6) {
                    let color = hue_color(&n.path, true);
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                    ui.painter().rect_filled(r, egui::CornerRadius::same(2), color);
                    ui.label(
                        RichText::new(omni_core::fmt::middle_truncate(&n.name, 16))
                            .size(Type::TINY)
                            .color(pal.text_dim),
                    );
                    ui.add_space(4.0);
                }
            });
        });
}

/// A stable colour per path, so the same folder keeps its colour between scans.
fn hue_color(path: &str, strong: bool) -> egui::Color32 {
    let mut h: u32 = 2166136261;
    for b in path.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32;
    let (s, v) = if strong { (0.62, 0.88) } else { (0.45, 0.72) };
    hsv(hue, s, v)
}

fn hsv(h: f32, s: f32, v: f32) -> egui::Color32 {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    egui::Color32::from_rgb(
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    )
}

fn categories(ui: &mut Ui, pal: &Palette, a: &omni_server::dto::AnalysisDto) {
    Card::new()
        .title("By type")
        .icon(Icon::Folder)
        .show(ui, pal, |ui| {
            if a.by_category.is_empty() {
                widgets::empty(ui, pal, Icon::Folder, "No files", "The scan found nothing");
                return;
            }
            for b in &a.by_category {
                ui.horizontal(|ui| {
                    let color = category_color(pal, &b.label);
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().rect_filled(r, egui::CornerRadius::same(2), color);
                    ui.add_space(4.0);
                    ui.label(RichText::new(&b.label).size(Type::SMALL).color(pal.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} · {:.0}%",
                                omni_core::fmt::bytes(b.bytes),
                                b.share * 100.0
                            ))
                            .size(Type::TINY)
                            .color(pal.text_dim),
                        );
                    });
                });
                widgets::usage_bar(ui, pal, b.share, Tone::Accent, 4.0);
                ui.add_space(3.0);
            }
        });
}

fn category_color(pal: &Palette, label: &str) -> egui::Color32 {
    let ext = match label {
        "Video" => "mkv",
        "Audio" => "flac",
        "Images" => "jpg",
        "Documents" => "pdf",
        "Archives" => "zip",
        "Code" => "rs",
        _ => "",
    };
    if ext.is_empty() {
        pal.text_dim
    } else {
        theme::ext_color(pal, ext)
    }
}

fn years(ui: &mut Ui, pal: &Palette, a: &omni_server::dto::AnalysisDto) {
    Card::new()
        .title("By year")
        .icon(Icon::Clock)
        .show(ui, pal, |ui| {
            if a.by_year.is_empty() {
                widgets::empty(ui, pal, Icon::Clock, "No dates", "Files had no modification time");
                return;
            }
            let w = ui.available_width();
            let h = 90.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h + 16.0), Sense::hover());
            let painter = ui.painter_at(rect);
            let max = a.by_year.iter().map(|b| b.bytes).max().unwrap_or(1).max(1);
            let n = a.by_year.len().max(1);
            let slot = rect.width() / n as f32;
            for (i, b) in a.by_year.iter().enumerate() {
                let bh = h * (b.bytes as f32 / max as f32);
                let x = rect.left() + slot * i as f32 + slot * 0.15;
                let bar = egui::Rect::from_min_size(
                    egui::pos2(x, rect.top() + h - bh),
                    Vec2::new(slot * 0.7, bh),
                );
                painter.rect_filled(bar, egui::CornerRadius::same(2), pal.accent.gamma_multiply(0.8));
                painter.text(
                    egui::pos2(x + slot * 0.35, rect.top() + h + 6.0),
                    egui::Align2::CENTER_TOP,
                    &b.label,
                    egui::FontId::proportional(Type::TINY),
                    pal.text_faint,
                );
            }
        });
}

fn largest(app: &mut App, ui: &mut Ui, pal: &Palette, a: &omni_server::dto::AnalysisDto) {
    Card::new()
        .title("Largest files")
        .icon(Icon::File)
        .show(ui, pal, |ui| {
            if a.largest.is_empty() {
                widgets::empty(ui, pal, Icon::File, "No files", "The scan found nothing");
                return;
            }
            let mut jump = None;
            for f in a.largest.iter().take(10) {
                let resp = ui
                    .horizontal(|ui| {
                        Icon::File.show(ui, 12.0, theme::ext_color(pal, &f.ext));
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(omni_core::fmt::middle_truncate(&f.name, 30))
                                    .size(Type::SMALL)
                                    .color(pal.text),
                            );
                            ui.label(
                                RichText::new(omni_core::fmt::middle_truncate(&f.path, 40))
                                    .size(Type::TINY)
                                    .color(pal.text_faint),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(omni_core::fmt::bytes(f.size))
                                    .size(Type::SMALL)
                                    .color(pal.text_dim),
                            );
                        });
                    })
                    .response;
                if resp.interact(Sense::click()).clicked() {
                    jump = Some(f.path.clone());
                }
            }
            if let Some(p) = jump {
                let parent = omni_vfs::parent(&p).to_string();
                app.left = crate::state::Pane::new(app.analyze_backend.clone());
                app.left.path = parent;
                app.go(crate::app::Tab::Explorer);
                app.load_pane(true);
            }
        });
}

fn duplicates(app: &mut App, ui: &mut Ui, pal: &Palette, a: &omni_server::dto::AnalysisDto) {
    let d = &a.duplicates;
    Card::new()
        .title("Duplicates")
        .icon(Icon::Copy)
        .show(ui, pal, |ui| {
            if d.groups == 0 {
                widgets::empty(
                    ui,
                    pal,
                    Icon::Check,
                    "No duplicates",
                    "No two files share the same content.",
                );
                return;
            }
            ui.horizontal(|ui| {
                widgets::badge(ui, pal, &format!("{} groups", d.groups), Tone::Warn);
                widgets::badge(ui, pal, &format!("{} files", d.files), Tone::Neutral);
                widgets::badge(
                    ui,
                    pal,
                    &format!("{} reclaimable", omni_core::fmt::bytes(d.reclaimable)),
                    Tone::Accent,
                );
            });
            ui.add_space(Space::SM);

            for g in d.sample.iter().take(8) {
                egui::Frame::new()
                    .fill(pal.bg_sunken)
                    .corner_radius(egui::CornerRadius::same(Space::RADIUS_SM))
                    .inner_margin(egui::Margin::symmetric(9, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            Icon::Copy.show(ui, 12.0, pal.warn);
                            ui.label(
                                RichText::new(format!(
                                    "{} × {} copies",
                                    omni_core::fmt::bytes(g.size),
                                    g.paths.len()
                                ))
                                .size(Type::TINY)
                                .color(pal.text_dim),
                            );
                        });
                        for (i, p) in g.paths.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if i == g.keep {
                                    widgets::badge(ui, pal, "keep", Tone::Ok);
                                } else {
                                    ui.add_space(30.0);
                                }
                                ui.label(
                                    RichText::new(omni_core::fmt::middle_truncate(p, 52))
                                        .size(Type::TINY)
                                        .color(if i == g.keep { pal.text } else { pal.text_faint }),
                                );
                            });
                        }
                    });
                ui.add_space(Space::XS);
            }

            ui.add_space(Space::XS);
            if widgets::button(ui, pal, "Clean up duplicates", Btn::Danger, Some(Icon::Scissors))
                .clicked()
            {
                let paths: Vec<String> = d
                    .sample
                    .iter()
                    .flat_map(|g| {
                        g.paths
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| *i != g.keep)
                            .map(|(_, p)| p.clone())
                    })
                    .collect();
                let n = paths.len();
                app.dialog = Dialog::Confirm(crate::state::ConfirmState {
                    title: format!("Delete {n} duplicate file(s)?"),
                    body: "One copy of each group is kept. Every file is checked again before \
                           it is deleted, so anything that changed is skipped."
                        .into(),
                    danger: true,
                    command: None,
                });
                app.pending_duplicate_cleanup = Some(paths);
            }
        });
}
