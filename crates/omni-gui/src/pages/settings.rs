//! Settings: everything configurable, grouped, saved on change.

use crate::state::App;
use crate::theme::{Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Card, Icon};
use egui::{Align, Layout, RichText, Sense, Ui, Vec2};
use omni_core::settings::{ConflictPolicy, SizeUnit, Theme};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let mut changed = false;

    Card::new()
        .title("Appearance")
        .icon(Icon::Eye)
        .show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Theme").size(Type::SMALL).color(pal.text_dim));
                for t in Theme::ALL {
                    if widgets::chip(ui, pal, t.label(), app.settings.theme == t).clicked() {
                        app.settings.theme = t;
                        changed = true;
                    }
                }
            });
            ui.add_space(Space::XS);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Accent").size(Type::SMALL).color(pal.text_dim));
                for hex in ["#5b8cff", "#3fc97a", "#e8b339", "#ef5a5a", "#b08ae8", "#6dd0c8"] {
                    let color = crate::theme::parse_hex(hex, pal.accent);
                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                    ui.painter()
                        .rect_filled(r, egui::CornerRadius::same(4), color);
                    if app.settings.accent == hex {
                        ui.painter().rect_stroke(
                            r,
                            egui::CornerRadius::same(4),
                            egui::Stroke::new(2.0, pal.text),
                            egui::StrokeKind::Outside,
                        );
                    }
                    if resp.clicked() {
                        app.settings.accent = hex.to_string();
                        changed = true;
                    }
                }
            });
            ui.add_space(Space::XS);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Scale").size(Type::SMALL).color(pal.text_dim));
                changed |= ui
                    .add(egui::Slider::new(&mut app.settings.ui_scale, 0.75..=2.0).fixed_decimals(2))
                    .changed();
                ui.add_space(Space::MD);
                ui.checkbox(&mut app.settings.reduce_motion, "Reduce motion");
            });
        });
    ui.add_space(Space::MD);

    Card::new()
        .title("Transfers")
        .icon(Icon::Sync)
        .show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Parallel").size(Type::SMALL).color(pal.text_dim));
                changed |= ui
                    .add(egui::DragValue::new(&mut app.settings.max_parallel_transfers).range(1..=32))
                    .changed();
                ui.label(
                    RichText::new("transfers at once")
                        .size(Type::TINY)
                        .color(pal.text_faint),
                );
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Bandwidth limit")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut app.settings.bandwidth_limit_kbps)
                            .range(0..=1_000_000)
                            .suffix(" KB/s"),
                    )
                    .changed();
                ui.label(
                    RichText::new(if app.settings.bandwidth_limit_kbps == 0 {
                        "unlimited"
                    } else {
                        ""
                    })
                    .size(Type::TINY)
                    .color(pal.text_faint),
                );
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Retries").size(Type::SMALL).color(pal.text_dim));
                changed |= ui
                    .add(egui::DragValue::new(&mut app.settings.retries).range(0..=20))
                    .changed();
                ui.add_space(Space::MD);
                changed |= ui
                    .checkbox(&mut app.settings.verify_after_copy, "Verify every copy")
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("On conflict")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                let current = app.settings.conflict_policy;
                egui::ComboBox::from_id_salt("conflict")
                    .selected_text(current.label())
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        for p in ConflictPolicy::ALL {
                            if ui
                                .selectable_value(&mut app.settings.conflict_policy, p, p.label())
                                .clicked()
                            {
                                changed = true;
                            }
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Upload chunk")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                let mut mib = (app.settings.upload_chunk_bytes / (1024 * 1024)).max(1) as u32;
                if ui
                    .add(egui::DragValue::new(&mut mib).range(1..=512).suffix(" MiB"))
                    .changed()
                {
                    app.settings.upload_chunk_bytes = mib as u64 * 1024 * 1024;
                    changed = true;
                }
            });
        });
    ui.add_space(Space::MD);

    Card::new()
        .title("Cache")
        .icon(Icon::Database)
        .show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Folder").size(Type::SMALL).color(pal.text_dim));
                let mut p = app.settings.cache_dir.to_string_lossy().to_string();
                if ui
                    .add(egui::TextEdit::singleline(&mut p).desired_width(320.0))
                    .changed()
                {
                    app.settings.cache_dir = p.into();
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Maximum size")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                let mut gib = (app.settings.cache_max_bytes / (1024 * 1024 * 1024)).max(1) as u32;
                if ui
                    .add(egui::DragValue::new(&mut gib).range(1..=512).suffix(" GiB"))
                    .changed()
                {
                    app.settings.cache_max_bytes = gib as u64 * 1024 * 1024 * 1024;
                    changed = true;
                }
                if widgets::button(ui, pal, "Clear cache", Btn::Quiet, Some(Icon::Trash)).clicked() {
                    let dir = app.settings.cache_dir.clone();
                    let n = remove_dir_contents(&dir);
                    app.banner = Some((
                        format!("Cleared {n} cached file(s) from {}", dir.display()),
                        Tone::Ok,
                    ));
                }
            });
        });
    ui.add_space(Space::MD);

    Card::new()
        .title("Mounts")
        .icon(Icon::Mount)
        .show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Mount folder")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                let mut p = app.settings.mount_dir.to_string_lossy().to_string();
                if ui
                    .add(egui::TextEdit::singleline(&mut p).desired_width(320.0))
                    .changed()
                {
                    app.settings.mount_dir = p.into();
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                changed |= ui
                    .checkbox(
                        &mut app.settings.mount_read_only_by_default,
                        "Mount read-only by default",
                    )
                    .changed();
                changed |= ui
                    .checkbox(&mut app.settings.mount_allow_other, "Allow other users")
                    .changed();
                changed |= ui
                    .checkbox(
                        &mut app.settings.auto_remount_on_start,
                        "Remount at startup",
                    )
                    .changed();
            });
        });
    ui.add_space(Space::MD);

    Card::new()
        .title("Analyzer and scanner")
        .icon(Icon::Chart)
        .show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Index refresh")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                let mut h = app.settings.analyzer_index_ttl_secs / 3600;
                if ui
                    .add(egui::DragValue::new(&mut h).range(1..=168).suffix(" h"))
                    .changed()
                {
                    app.settings.analyzer_index_ttl_secs = h * 3600;
                    changed = true;
                }
                ui.add_space(Space::MD);
                ui.label(
                    RichText::new("Hash files up to")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                let mut mib = app.settings.analyzer_hash_limit_bytes / (1024 * 1024);
                if ui
                    .add(egui::DragValue::new(&mut mib).range(1..=65536).suffix(" MiB"))
                    .changed()
                {
                    app.settings.analyzer_hash_limit_bytes = mib * 1024 * 1024;
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Scan throttle")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut app.settings.scan_throttle_kbps)
                            .range(0..=1_000_000)
                            .suffix(" KB/s"),
                    )
                    .changed();
                ui.add_space(Space::MD);
                ui.label(
                    RichText::new("Schedule")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                changed |= ui
                    .add(
                        egui::TextEdit::singleline(&mut app.settings.scan_schedule_cron)
                            .desired_width(110.0)
                            .hint_text("0 3 * * *"),
                    )
                    .changed();
                let ok = app.settings.scan_schedule_cron.trim().is_empty()
                    || omni_sync::schedule::validate(&app.settings.scan_schedule_cron).is_ok();
                ui.label(
                    RichText::new(if ok { "minute hour dom month dow" } else { "invalid" })
                        .size(Type::TINY)
                        .color(if ok { pal.text_faint } else { pal.err }),
                );
            });
        });
    ui.add_space(Space::MD);

    Card::new()
        .title("Advanced")
        .icon(Icon::Settings)
        .show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Log level")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                egui::ComboBox::from_id_salt("loglevel")
                    .selected_text(&app.settings.log_level)
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for l in ["error", "warn", "info", "debug", "trace"] {
                            if ui
                                .selectable_value(&mut app.settings.log_level, l.to_string(), l)
                                .clicked()
                            {
                                changed = true;
                            }
                        }
                    });
                ui.add_space(Space::MD);
                ui.label(
                    RichText::new("Sizes")
                        .size(Type::SMALL)
                        .color(pal.text_dim),
                );
                for u in [SizeUnit::Binary, SizeUnit::Decimal] {
                    let label = if u == SizeUnit::Binary { "GiB" } else { "GB" };
                    if widgets::chip(ui, pal, label, app.settings.size_unit == u).clicked() {
                        app.settings.size_unit = u;
                        changed = true;
                    }
                }
            });
            ui.horizontal(|ui| {
                changed |= ui
                    .checkbox(&mut app.settings.confirm_delete, "Confirm before deleting")
                    .changed();
                changed |= ui
                    .checkbox(&mut app.settings.check_updates, "Check for updates")
                    .changed();
            });
        });
    ui.add_space(Space::MD);

    system_deps(app, ui, pal);
    ui.add_space(Space::MD);

    updates(app, ui, pal);
    ui.add_space(Space::MD);

    about(app, ui, pal);
    ui.add_space(Space::MD);
    logs(app, ui, pal);

    if changed {
        app.save_settings();
    }
}

/// What this machine is missing, and the command that fixes it.
///
/// Installs are never run on their own: they change the machine and usually
/// need a password, so the command is shown and the user runs it (or approves
/// it) themselves.
fn system_deps(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let report = omni_server::deps::report();
    if report.lines.iter().all(|i| i.state == "present") {
        return;
    }
    Card::new()
        .title("System requirements")
        .icon(Icon::Warn)
        .show(ui, pal, |ui| {
            for item in &report.lines {
                ui.horizontal(|ui| {
                    let missing = item.state == "missing";
                    let color = if missing {
                        if item.optional {
                            pal.warn
                        } else {
                            pal.err
                        }
                    } else {
                        pal.ok
                    };
                    Icon::Check.show(ui, 13.0, color);
                    ui.label(
                        RichText::new(&item.name)
                            .size(Type::SMALL)
                            .color(pal.text),
                    );
                    ui.label(
                        RichText::new(&item.detail)
                            .size(Type::TINY)
                            .color(pal.text_faint),
                    );
                });
            }
            if !report.commands.is_empty() {
                ui.add_space(Space::SM);
                ui.label(
                    RichText::new("Run one of these, then reopen OmniDrive:")
                        .size(Type::TINY)
                        .color(pal.text_dim),
                );
                for c in &report.commands {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(c)
                                .size(Type::TINY)
                                .family(egui::FontFamily::Monospace)
                                .color(pal.accent),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::button(ui, pal, "Copy", Btn::Ghost, Some(Icon::Copy))
                                .clicked()
                            {
                                ui.ctx().copy_text(c.clone());
                                app.banner =
                                    Some((format!("Copied: {c}"), crate::theme::Tone::Ok));
                            }
                        });
                    });
                }
            }
            ui.add_space(Space::XS);
            ui.label(
                RichText::new("OmniDrive never installs software on its own.")
                    .size(Type::TINY)
                    .color(pal.text_faint),
            );
        });
}

/// Update status and the button that acts on it.
fn updates(app: &mut App, ui: &mut Ui, pal: &Palette) {
    Card::new()
        .title("Updates")
        .icon(Icon::ArrowUp)
        .show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("Installed version {}", omni_core::VERSION))
                            .size(Type::SMALL)
                            .color(pal.text),
                    );
                    match &app.update {
                        Some(omni_update::Check::UpToDate { current }) => ui.label(
                            RichText::new(format!("You are on the latest release ({current})"))
                                .size(Type::TINY)
                                .color(pal.ok),
                        ),
                        Some(omni_update::Check::UpdateAvailable { current, latest, .. }) => ui.label(
                            RichText::new(format!("{current} → {latest} available"))
                                .size(Type::TINY)
                                .color(pal.accent),
                        ),
                        Some(omni_update::Check::Unreachable(e)) => ui.label(
                            RichText::new(format!("Could not reach the release feed: {e}"))
                                .size(Type::TINY)
                                .color(pal.text_faint),
                        ),
                        None => ui.label(
                            RichText::new(if app.update_busy {
                                "Checking…"
                            } else {
                                "Not checked yet"
                            })
                            .size(Type::TINY)
                            .color(pal.text_faint),
                        ),
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if app.update_ready {
                        widgets::badge(ui, pal, "restart to finish", Tone::Ok);
                    } else if let Some((done, total)) = app.update_progress {
                        let frac = if total > 0 {
                            done as f32 / total as f32
                        } else {
                            0.0
                        };
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_width(150.0)
                                .text(omni_core::fmt::bytes(done)),
                        );
                    } else if app.update_busy {
                        ui.add(egui::Spinner::new().size(15.0).color(pal.accent));
                    } else {
                        let label = match &app.update {
                            Some(omni_update::Check::UpdateAvailable { .. }) => "Install",
                            Some(omni_update::Check::UpToDate { .. }) => "Check again",
                            _ => "Check now",
                        };
                        let kind = if matches!(
                            app.update,
                            Some(omni_update::Check::UpdateAvailable { .. })
                        ) {
                            Btn::Primary
                        } else {
                            Btn::Quiet
                        };
                        if widgets::button(ui, pal, label, kind, Some(Icon::Refresh)).clicked() {
                            match &app.update {
                                Some(omni_update::Check::UpdateAvailable { asset, .. }) => {
                                    if let Some(a) = asset.clone() {
                                        app.start_update(a);
                                    }
                                }
                                _ => app.check_for_updates(),
                            }
                        }
                    }
                });
            });

            if let Some(omni_update::Check::UpdateAvailable {
                asset: Some(a), ..
            }) = &app.update
            {
                    ui.add_space(Space::XS);
                    ui.label(
                        RichText::new(format!("{} · {}", a.name, omni_core::fmt::bytes(a.size)))
                            .size(Type::TINY)
                            .color(pal.text_faint),
                    );
                }

            ui.add_space(Space::XS);
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut app.settings.check_updates, "Check automatically at startup")
                    .changed()
                {
                    app.save_settings();
                }
            });
            ui.label(
                RichText::new(
                    "Downloads come from the GitHub release for this repository and replace the                      running program in place. Nothing is downloaded twice.",
                )
                .size(Type::TINY)
                .color(pal.text_faint),
            );
        });
}

fn about(app: &App, ui: &mut Ui, pal: &Palette) {
    let info = app.svc.info();
    Card::new()
        .title("About")
        .icon(Icon::Info)
        .show(ui, pal, |ui| {
            widgets::kv(ui, pal, "Version", &info.version);
            widgets::kv(ui, pal, "System", &format!("{} {}", info.os, info.arch));
            widgets::kv(ui, pal, "Data folder", &info.data_dir);
            widgets::kv(ui, pal, "Cache folder", &info.cache_dir);
            widgets::kv(ui, pal, "Config file", &info.config_path);
            widgets::kv(
                ui,
                pal,
                "Mounting",
                if info.fuse_available {
                    "available"
                } else {
                    "not available on this machine"
                },
            );
            widgets::kv(
                ui,
                pal,
                "SMART",
                if info.smartctl_available {
                    "available"
                } else {
                    "smartmontools not installed"
                },
            );
            ui.add_space(Space::XS);
            ui.label(
                RichText::new(
                    "Credentials are stored outside the repository, in files only your user can read. \
                     Nothing secret is ever written to a config file or committed to git.",
                )
                .size(Type::TINY)
                .color(pal.text_faint),
            );
        });
}

fn logs(app: &mut App, ui: &mut Ui, pal: &Palette) {
    Card::new()
        .title("Log")
        .icon(Icon::List)
        .show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut app.log_filter)
                        .hint_text("filter")
                        .desired_width(180.0),
                );
                ui.label(
                    RichText::new(format!("{} lines", app.logs.len()))
                        .size(Type::TINY)
                        .color(pal.text_faint),
                );
            });
            ui.add_space(Space::XS);
            egui::ScrollArea::vertical()
                .max_height(220.0)
                .stick_to_bottom(true)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let filter = app.log_filter.to_lowercase();
                    for (level, target, message) in app.logs.iter().rev().take(300) {
                        if !filter.is_empty()
                            && !message.to_lowercase().contains(&filter)
                            && !target.to_lowercase().contains(&filter)
                        {
                            continue;
                        }
                        let color = match level.as_str() {
                            "error" => pal.err,
                            "warn" => pal.warn,
                            "debug" | "trace" => pal.text_faint,
                            _ => pal.text_dim,
                        };
                        ui.horizontal_top(|ui| {
                            ui.label(
                                RichText::new(format!("{level:>5}"))
                                    .size(Type::TINY)
                                    .family(egui::FontFamily::Monospace)
                                    .color(color),
                            );
                            ui.label(
                                RichText::new(message)
                                    .size(Type::TINY)
                                    .family(egui::FontFamily::Monospace)
                                    .color(pal.text),
                            );
                        });
                    }
                });
            let _ = (Align::Min, Vec2::ZERO);
        });
}

fn remove_dir_contents(dir: &std::path::Path) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for e in rd.flatten() {
        let p = e.path();
        let ok = if p.is_dir() {
            std::fs::remove_dir_all(&p).is_ok()
        } else {
            std::fs::remove_file(&p).is_ok()
        };
        if ok {
            n += 1;
        }
    }
    n
}
