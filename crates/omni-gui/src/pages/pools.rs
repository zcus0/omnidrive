//! The DrivePool page: the flagship screen.
//!
//! A pool is the thing most users came for, so this page shows capacity,
//! per-disk health, placement rules and the repair actions in one place.

use crate::app::Tab;
use crate::state::{App, Dialog, Load};
use crate::theme::{Palette, Space, Tone, Type};

/// One table row, tall enough for a two-line cell.
const ROW_H: f32 = 44.0;
use crate::widgets::{self, Btn, Card, Icon};
use egui::{Align, Layout, RichText, Sense, Ui, Vec2};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    if app.pools_load == Load::Busy && app.pools.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(20.0).color(pal.accent));
        });
        return;
    }
    if app.pools.is_empty() {
        Card::new().show(ui, pal, |ui| {
            widgets::empty(
                ui,
                pal,
                Icon::Pool,
                "No pools yet",
                "A pool merges several disks into one volume, with as many copies of \
                 each file as you choose.",
            );
            ui.vertical_centered(|ui| {
                if widgets::button(ui, pal, "Create your first pool", Btn::Primary, Some(Icon::Plus))
                    .clicked()
                {
                    app.dialog = Dialog::CreatePool(Default::default());
                }
            });
        });
        return;
    }

    if app.pool_selected.is_none() {
        app.pool_selected = app.pools.first().map(|p| p.id.clone());
    }

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("POOLS")
                .size(Type::TINY)
                .color(pal.text_faint)
                .strong(),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "New pool", Btn::Primary, Some(Icon::Plus)).clicked() {
                app.dialog = Dialog::CreatePool(Default::default());
            }
        });
    });
    ui.add_space(Space::XS);

    // Pool selector as chips, which reads better than a dropdown for a handful.
    let ids: Vec<(String, String, u8, u64)> = app
        .pools
        .iter()
        .map(|p| (p.id.clone(), p.name.clone(), p.stats.total_disks as u8, p.stats.degraded_files))
        .collect();
    let mut pick = None;
    ui.horizontal_wrapped(|ui| {
        for (id, name, disks, degraded) in &ids {
            let active = app.pool_selected.as_deref() == Some(id.as_str());
            let label = if *degraded > 0 {
                format!("{name}  ⚠ {degraded}")
            } else {
                format!("{name}  ({disks} disk)")
            };
            if widgets::chip(ui, pal, &label, active).clicked() {
                pick = Some(id.clone());
            }
        }
    });
    if let Some(p) = pick {
        app.pool_selected = Some(p);
    }
    ui.add_space(Space::MD);

    let Some(pool) = app
        .pools
        .iter()
        .find(|p| Some(&p.id) == app.pool_selected.as_ref())
        .cloned()
    else {
        return;
    };

    summary(app, ui, pal, &pool);
    ui.add_space(Space::MD);
    disks(app, ui, pal, &pool);
    ui.add_space(Space::MD);
    rules(ui, pal, &pool);
    ui.add_space(Space::MD);
    actions(app, ui, pal, &pool);
}

fn summary(app: &App, ui: &mut Ui, pal: &Palette, pool: &omni_server::dto::PoolDto) {
    let s = &pool.stats;
    Card::new().show(ui, pal, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(&pool.name)
                        .size(Type::H2)
                        .strong()
                        .color(pal.text),
                );
                ui.label(
                    RichText::new(format!(
                        "{} disk(s) · {} copies per file",
                        s.total_disks, pool.duplication
                    ))
                    .size(Type::SMALL)
                    .color(pal.text_dim),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if s.degraded_files > 0 {
                    widgets::badge(ui, pal, &format!("{} degraded", s.degraded_files), Tone::Err);
                } else {
                    widgets::badge(ui, pal, "all copies present", Tone::Ok);
                }
                let _ = app;
            });
        });
        ui.add_space(Space::MD);

        // Four headline figures.
        crate::pages::grid(ui, 4, 150.0, Space::MD, |ui, i| {
        let (label, value, tone) = match i {
            0 => ("CAPACITY", omni_core::fmt::bytes(s.capacity), Tone::Neutral),
            1 => ("USED BY POOL", omni_core::fmt::bytes(s.stored_bytes), Tone::Accent),
            2 => ("YOUR FILES", omni_core::fmt::bytes(s.unique_bytes), Tone::Info),
            _ => (
                "OVERHEAD",
                omni_core::fmt::bytes(s.stored_bytes.saturating_sub(s.unique_bytes)),
                Tone::Neutral,
            ),
        };
        widgets::stat(ui, pal, label, &value, tone);
    });
        ui.add_space(Space::SM);

        let frac = if s.capacity > 0 {
            (s.capacity - s.free) as f32 / s.capacity as f32
        } else {
            0.0
        };
        let tone = if frac > 0.92 {
            Tone::Err
        } else if frac > 0.8 {
            Tone::Warn
        } else {
            Tone::Accent
        };
        widgets::usage_bar(ui, pal, frac, tone, 7.0);
        ui.add_space(4.0);
        widgets::kv(
            ui,
            pal,
            &format!("{} file(s) · {} free", s.file_count, omni_core::fmt::bytes(s.free)),
            &format!("{}/{} disks healthy", s.healthy_disks, s.total_disks),
        );
    });
}

fn disks(app: &mut App, ui: &mut Ui, pal: &Palette, pool: &omni_server::dto::PoolDto) {
    let mut evacuate = None;
    let mut remove = None;
    let mut quota: Option<(String, u8, u64)> = None;

    Card::new()
        .title("Member disks")
        .icon(Icon::Disk)
        .show(ui, pal, |ui| {
            if pool.disks.is_empty() {
                widgets::empty(ui, pal, Icon::Disk, "No members", "Add a folder on each disk");
                return;
            }
            egui::Grid::new("pool-disks")
                .num_columns(6)
                .spacing([12.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    for h in ["Disk", "Path", "Used", "Quota", "Status", ""] {
                        ui.label(
                            RichText::new(h)
                                .size(Type::TINY)
                                .color(pal.text_faint)
                                .strong(),
                        );
                    }
                    ui.end_row();

                    for d in &pool.disks {
                        // Every cell is the same height and starts at the same
                        // y, so a one-line cell cannot ride higher than a
                        // two-line one.
                        ui.allocate_ui_with_layout(
                            Vec2::new(190.0, ROW_H),
                            egui::Layout::left_to_right(Align::Center)
                                .with_cross_align(Align::Center),
                            |ui| {
                                Icon::Disk.show(
                                    ui,
                                    13.0,
                                    if d.online { pal.info } else { pal.err },
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(&d.label).size(Type::SMALL).color(pal.text),
                                );
                            },
                        );

                        let short = omni_core::fmt::middle_truncate(&d.path, 28);
                        ui.allocate_ui_with_layout(
                            Vec2::new(200.0, ROW_H),
                            egui::Layout::left_to_right(Align::Center)
                                .with_cross_align(Align::Center),
                            |ui| {
                                ui.label(
                                    RichText::new(short).size(Type::TINY).color(pal.text_dim),
                                )
                                .on_hover_text(&d.path);
                            },
                        );

                        ui.allocate_ui_with_layout(
                            Vec2::new(180.0, ROW_H),
                            egui::Layout::top_down(Align::Min),
                            |ui| {
                                ui.add_space(3.0);
                                widgets::usage_bar(
                                    ui,
                                    pal,
                                    d.used_pct / 100.0,
                                    if d.used_pct > 92.0 {
                                        Tone::Err
                                    } else if d.used_pct > 80.0 {
                                        Tone::Warn
                                    } else {
                                        Tone::Accent
                                    },
                                    5.0,
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} of {}",
                                        omni_core::fmt::bytes(d.used),
                                        omni_core::fmt::bytes(d.capacity)
                                    ))
                                    .size(Type::TINY)
                                    .color(pal.text_faint),
                                );
                            },
                        );

                        ui.horizontal(|ui| {
                            let mut pct = d.quota_pct;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut pct)
                                        .range(0..=100)
                                        .speed(1.0)
                                        .suffix("%"),
                                )
                                .changed()
                            {
                                quota = Some((d.id.clone(), pct, d.quota_bytes));
                            }
                            if d.over_quota {
                                widgets::badge(ui, pal, "over", Tone::Warn);
                            }
                        });

                        ui.horizontal(|ui| {
                            if !d.online {
                                widgets::badge(ui, pal, "offline", Tone::Err);
                            }
                            if d.damaged {
                                widgets::badge(ui, pal, "damaged", Tone::Err);
                            }
                            if d.read_only {
                                widgets::badge(ui, pal, "read-only", Tone::Neutral);
                            }
                            if d.online && !d.damaged && !d.read_only {
                                widgets::badge(ui, pal, &d.role, Tone::Info);
                            }
                        });

                        ui.horizontal_centered(|ui| {
                            if (d.damaged || !d.online)
                                && widgets::button(ui, pal, "Evacuate", Btn::Danger, Some(Icon::Shield))
                                    .clicked()
                                {
                                    evacuate = Some(d.id.clone());
                                }
                            if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::Close)).clicked() {
                                remove = Some(d.id.clone());
                            }
                        });
                        ui.end_row();
                    }
                });

            ui.add_space(Space::SM);
            ui.horizontal_centered(|ui| {
                if widgets::button(ui, pal, "Add a disk", Btn::Quiet, Some(Icon::Plus)).clicked() {
                    app.banner = Some((
                        "Paste the absolute path of a folder on the new disk, then press Add"
                            .into(),
                        Tone::Info,
                    ));
                }
                let mut path = String::new();
                ui.add(
                    egui::TextEdit::singleline(&mut path)
                        .hint_text("/mnt/disk2/media")
                        .desired_width(220.0),
                );
                if widgets::button(ui, pal, "Add", Btn::Ghost, None).clicked()
                    && !path.trim().is_empty()
                {
                    match app.svc.pool_add_disk(&pool.id, path.trim()) {
                        Ok(_) => {
                            app.load_pools();
                            app.banner = Some(("Disk added".into(), Tone::Ok));
                        }
                        Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                    }
                }
            });
        });

    if let Some((disk, pct, bytes)) = quota {
        let _ = app.svc.pool_set_quota(&pool.id, &disk, pct, bytes);
    }
    if let Some(disk) = evacuate {
        match app.svc.pool_evacuate(&pool.id, &disk) {
            Ok(m) => app.banner = Some((m, Tone::Ok)),
            Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
        }
        app.load_pools();
    }
    if let Some(disk) = remove {
        let label = pool
            .disks
            .iter()
            .find(|d| d.id == disk)
            .map(|d| d.label.clone())
            .unwrap_or(disk.clone());
        app.dialog = Dialog::Confirm(crate::state::ConfirmState {
            title: format!("Remove {label} from the pool?"),
            body: "Any file that exists only on this disk is moved to another member first. \
                   If there is no room, nothing is removed."
                .into(),
            danger: true,
            command: None,
        });
        app.pending_delete = None;
        app.pending_command = None;
        // The removal itself runs immediately after confirmation.
        app.pending_remove_disk = Some((pool.id.clone(), disk));
    }
}

fn rules(ui: &mut Ui, pal: &Palette, pool: &omni_server::dto::PoolDto) {
    Card::new()
        .title("Placement rules")
        .icon(Icon::Filter)
        .show(ui, pal, |ui| {
            if pool.rules.is_empty() {
                widgets::empty(
                    ui,
                    pal,
                    Icon::Filter,
                    "No rules",
                    "Every file goes to the disk with the most free space. Add rules to \
                     pin folders or sizes to specific disks.",
                );
                return;
            }
            for r in &pool.rules {
                ui.horizontal(|ui| {
                    widgets::badge(
                        ui,
                        pal,
                        &r.kind,
                        if r.kind == "folder" { Tone::Info } else { Tone::Accent },
                    );
                    ui.label(RichText::new(&r.pattern).size(Type::SMALL).color(pal.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(&r.detail).size(Type::TINY).color(pal.text_dim));
                    });
                });
            }
            ui.add_space(Space::XS);
            ui.label(
                RichText::new("Rules are edited in Settings.")
                    .size(Type::TINY)
                    .color(pal.text_faint),
            );
        });
}

fn actions(app: &mut App, ui: &mut Ui, pal: &Palette, pool: &omni_server::dto::PoolDto) {
    Card::new()
        .title("Integrity and balance")
        .icon(Icon::Shield)
        .show(ui, pal, |ui| {
            ui.horizontal_wrapped(|ui| {
                if widgets::button(ui, pal, "Verify", Btn::Quiet, Some(Icon::Check)).clicked() {
                    match app.svc.pool_verify(&pool.id) {
                        Ok(m) => app.banner = Some((m, Tone::Ok)),
                        Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                    }
                    app.load_pools();
                }
                if widgets::button(ui, pal, "Repair", Btn::Quiet, Some(Icon::Refresh)).clicked() {
                    match app.svc.pool_repair(&pool.id) {
                        Ok(m) => app.banner = Some((m, Tone::Ok)),
                        Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                    }
                    app.load_pools();
                }
                if widgets::button(ui, pal, "Replicate", Btn::Quiet, Some(Icon::Layers)).clicked() {
                    match app.svc.pool_duplicate(&pool.id) {
                        Ok(m) => app.banner = Some((m, Tone::Ok)),
                        Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                    }
                    app.load_pools();
                }
                if widgets::button(ui, pal, "Plan balance", Btn::Quiet, Some(Icon::Chart)).clicked()
                {
                    match app.svc.pool_balance_plan(&pool.id) {
                        Ok(plan) if plan.is_empty() => {
                            app.banner = Some(("The pool is already balanced".into(), Tone::Ok))
                        }
                        Ok(plan) => {
                            let body = plan
                                .iter()
                                .take(12)
                                .map(|(what, size)| {
                                    format!("{what}  ({})", omoi(*size))
                                })
                                .collect::<Vec<_>>()
                                .join("\n");
                            app.dialog = Dialog::Confirm(crate::state::ConfirmState {
                                title: format!("{} file(s) would move", plan.len()),
                                body,
                                danger: false,
                                command: Some(omni_server::dto::Command::PoolBalanceApply {
                                    id: pool.id.clone(),
                                }),
                            });
                        }
                        Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                    }
                }
                if widgets::button(ui, pal, "Delete pool", Btn::Danger, Some(Icon::Trash)).clicked()
                {
                    app.dialog = Dialog::Confirm(crate::state::ConfirmState {
                        title: format!("Delete pool '{}'?", pool.name),
                        body: "The files stay on the disks, in .omnipool/<pool>/ on each member. \
                               Only the pool definition is removed."
                            .into(),
                        danger: true,
                        command: Some(omni_server::dto::Command::DeletePool {
                            id: pool.id.clone(),
                        }),
                    });
                }
            });
            ui.add_space(Space::SM);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Copies per file")
                        .size(Type::TINY)
                        .color(pal.text_dim),
                );
                for d in 1u8..=3 {
                    if widgets::chip(ui, pal, &format!("x{d}"), pool.duplication == d).clicked() {
                        match app.svc.pool_set_duplication(&pool.id, d) {
                            Ok(_) => app.load_pools(),
                            Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                        }
                    }
                }
            });
            if pool.stats.pending_bytes > 0 {
                ui.add_space(Space::XS);
                ui.label(
                    RichText::new(format!(
                        "{} of copies are still to be written — press Replicate",
                        omoi(pool.stats.pending_bytes)
                    ))
                    .size(Type::TINY)
                    .color(pal.warn),
                );
            }
            let _ = (app.shell.tab == Tab::Pools, Vec2::ZERO, Sense::hover());
        });
}

fn omoi(bytes: u64) -> String {
    omni_core::fmt::bytes(bytes)
}
