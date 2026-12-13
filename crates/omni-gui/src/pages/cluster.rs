//! The Air Cluster page: many cloud accounts as one volume.

use crate::state::{App, Dialog, Load};
use crate::theme::{Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Card, Icon};
use egui::{Align, Layout, RichText, Ui};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    if app.clusters_load == Load::Busy && app.clusters.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(20.0).color(pal.accent));
        });
        return;
    }
    if app.clusters.is_empty() {
        Card::new().show(ui, pal, |ui| {
            widgets::empty(
                ui,
                pal,
                Icon::Cluster,
                "No clusters yet",
                "A cluster turns several cloud accounts into one volume: three free 15 GB \
                 accounts behave like a single 45 GB drive, with copies on different accounts.",
            );
            ui.vertical_centered(|ui| {
                if widgets::button(ui, pal, "Create a cluster", Btn::Primary, Some(Icon::Plus))
                    .clicked()
                {
                    app.dialog = Dialog::CreateCluster(Default::default());
                }
            });
        });
        return;
    }

    if app.cluster_selected.is_none() {
        app.cluster_selected = app.clusters.first().map(|c| c.id.clone());
    }

    ui.horizontal(|ui| {
        let mut pick = None;
        for c in &app.clusters {
            let active = app.cluster_selected.as_deref() == Some(c.id.as_str());
            if widgets::chip(ui, pal, &c.name, active).clicked() {
                pick = Some(c.id.clone());
            }
        }
        if let Some(p) = pick {
            app.cluster_selected = Some(p);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "New cluster", Btn::Primary, Some(Icon::Plus)).clicked() {
                app.dialog = Dialog::CreateCluster(Default::default());
            }
        });
    });
    ui.add_space(Space::MD);

    let Some(c) = app
        .clusters
        .iter()
        .find(|c| Some(&c.id) == app.cluster_selected.as_ref())
        .cloned()
    else {
        return;
    };

    let mut rebalance = false;
    let mut delete = false;

    Card::new().show(ui, pal, |ui| {
        ui.horizontal(|ui| {
            Icon::Cluster.show(ui, 17.0, pal.accent);
            ui.add_space(5.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(&c.name).size(Type::H2).strong().color(pal.text));
                ui.label(
                    RichText::new(format!(
                        "{} member(s) · {} copies per file",
                        c.members.len(),
                        c.redundancy
                    ))
                    .size(Type::SMALL)
                    .color(pal.text_dim),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if c.degraded_files > 0 {
                    widgets::badge(ui, pal, &format!("{} degraded", c.degraded_files), Tone::Err);
                } else {
                    widgets::badge(ui, pal, "fully replicated", Tone::Ok);
                }
                if c.encrypted {
                    widgets::badge(ui, pal, "encrypted", Tone::Info);
                }
            });
        });
        ui.add_space(Space::MD);

        ui.columns(3, |cols| {
            widgets::stat(
                &mut cols[0],
                pal,
                "TOTAL",
                &omni_core::fmt::bytes(c.total),
                Tone::Neutral,
            );
            widgets::stat(
                &mut cols[1],
                pal,
                "FREE",
                &omni_core::fmt::bytes(c.free),
                if c.free == 0 { Tone::Warn } else { Tone::Ok },
            );
            widgets::stat(
                &mut cols[2],
                pal,
                "FILES",
                &omni_core::fmt::count(c.file_count),
                Tone::Info,
            );
        });
        ui.add_space(Space::SM);
        let frac = if c.total > 0 {
            (c.total - c.free) as f32 / c.total as f32
        } else {
            0.0
        };
        widgets::usage_bar(ui, pal, frac, Tone::Accent, 7.0);
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!(
                "{} of {} used across all accounts",
                omni_core::fmt::bytes(c.total - c.free),
                omni_core::fmt::bytes(c.total)
            ))
            .size(Type::TINY)
            .color(pal.text_faint),
        );
    });

    ui.add_space(Space::MD);

    Card::new()
        .title("Members")
        .icon(Icon::Cloud)
        .show(ui, pal, |ui| {
            egui::Grid::new("cluster-members")
                .num_columns(5)
                .spacing([14.0, 7.0])
                .striped(true)
                .show(ui, |ui| {
                    for h in ["Account", "Prefix", "Free", "Weight", "Status"] {
                        ui.label(
                            RichText::new(h)
                                .size(Type::TINY)
                                .color(pal.text_faint)
                                .strong(),
                        );
                    }
                    ui.end_row();
                    for m in &c.members {
                        ui.label(
                            RichText::new(app.svc.backend_name(&m.backend))
                                .size(Type::SMALL)
                                .color(pal.text),
                        );
                        ui.label(
                            RichText::new(if m.prefix.is_empty() {
                                "—".to_string()
                            } else {
                                m.prefix.clone()
                            })
                            .size(Type::TINY)
                            .color(pal.text_dim),
                        );
                        ui.horizontal(|ui| {
                            let frac = if m.total > 0 {
                                (m.total - m.free) as f32 / m.total as f32
                            } else {
                                0.0
                            };
                            widgets::usage_bar(ui, pal, frac, Tone::Accent, 5.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} / {}",
                                    omni_core::fmt::bytes(m.free),
                                    omni_core::fmt::bytes(m.total)
                                ))
                                .size(Type::TINY)
                                .color(pal.text_faint),
                            );
                        });
                        ui.label(
                            RichText::new(format!("{}×", m.weight))
                                .size(Type::TINY)
                                .color(pal.text_dim),
                        );
                        ui.horizontal(|ui| {
                            if m.online {
                                if m.read_only {
                                    widgets::badge(ui, pal, "read-only", Tone::Warn);
                                } else {
                                    widgets::badge(ui, pal, "online", Tone::Ok);
                                }
                            } else {
                                widgets::badge(ui, pal, "offline", Tone::Err);
                            }
                            if m.priority > 0 {
                                widgets::badge(ui, pal, &format!("p{}", m.priority), Tone::Neutral);
                            }
                        });
                        ui.end_row();
                    }
                });
        });

    ui.add_space(Space::MD);

    Card::new()
        .title("Maintenance")
        .icon(Icon::Shield)
        .show(ui, pal, |ui| {
            ui.horizontal_wrapped(|ui| {
                if widgets::button(ui, pal, "Replicate", Btn::Quiet, Some(Icon::Layers)).clicked() {
                    match app.svc.cluster_rebalance(&c.id) {
                        Ok(m) => app.banner = Some((m, Tone::Ok)),
                        Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                    }
                    app.load_clusters();
                }
                if widgets::button(ui, pal, "Copies per file", Btn::Ghost, Some(Icon::Copy)).clicked()
                {
                    app.banner = Some((
                        "Redundancy is set when the cluster is created".into(),
                        Tone::Info,
                    ));
                }
                if widgets::button(ui, pal, "Delete cluster", Btn::Danger, Some(Icon::Trash))
                    .clicked()
                {
                    delete = true;
                }
            });
            ui.add_space(Space::XS);
            ui.label(
                RichText::new(
                    "Files are spread across the accounts with the most free space. \
                     Replicate re-writes copies that are missing after an account fails.",
                )
                .size(Type::TINY)
                .color(pal.text_faint),
            );
            let _ = (rebalance, );
        });

    if delete {
        app.dialog = Dialog::Confirm(crate::state::ConfirmState {
            title: format!("Delete cluster '{}'?", c.name),
            body: "The files stay in your accounts. Only the cluster definition and its file map \
                   are removed."
                .into(),
            danger: true,
            command: Some(omni_server::dto::Command::DeleteCluster { id: c.id.clone() }),
        });
    }
    rebalance = false;
    if rebalance {
        let _ = app.svc.cluster_rebalance(&c.id);
    }
}
