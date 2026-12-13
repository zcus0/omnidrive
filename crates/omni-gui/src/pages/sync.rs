//! Sync jobs: scheduled and on-demand copying between any two backends.

use crate::state::{App, Dialog, Load};
use crate::theme::{Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Card, Icon};
use egui::{Align, Layout, RichText, Ui};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "{} job(s) · {} running",
                app.jobs.len(),
                app.jobs.iter().filter(|j| j.running).count()
            ))
            .size(Type::SMALL)
            .color(pal.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "New job", Btn::Primary, Some(Icon::Plus)).clicked() {
                app.dialog = Dialog::CreateJob(Default::default());
            }
            let running = app.jobs.iter().any(|j| j.running);
            if running {
                if widgets::button(ui, pal, "Cancel all", Btn::Danger, Some(Icon::Stop)).clicked() {
                    let n = app.svc.cancel_all();
                    app.banner = Some((format!("{n} job(s) cancelled"), Tone::Info));
                    app.load_jobs();
                }
            }
        });
    });
    ui.add_space(Space::MD);

    if app.jobs_load == Load::Busy && app.jobs.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(20.0).color(pal.accent));
        });
        return;
    }
    if app.jobs.is_empty() {
        Card::new().show(ui, pal, |ui| {
            widgets::empty(
                ui,
                pal,
                Icon::Sync,
                "No sync jobs",
                "A job copies a folder from one backend to another, on demand or on a schedule.",
            );
            ui.vertical_centered(|ui| {
                if widgets::button(ui, pal, "Create a job", Btn::Primary, Some(Icon::Plus)).clicked()
                {
                    app.dialog = Dialog::CreateJob(Default::default());
                }
            });
        });
        modes_legend(ui, pal);
        return;
    }

    let jobs = app.jobs.clone();
    let mut run: Option<(String, bool)> = None;
    let mut cancel: Option<String> = None;
    let mut delete: Option<(String, String)> = None;

    for j in &jobs {
        Card::new().show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                Icon::Sync.show(
                    ui,
                    15.0,
                    if j.running {
                        pal.accent
                    } else if j.last_ok {
                        pal.ok
                    } else if j.last_run > 0 {
                        pal.err
                    } else {
                        pal.text_faint
                    },
                );
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(&j.name).size(Type::BODY).strong().color(pal.text),
                    );
                    ui.label(
                        RichText::new(format!(
                            "{}:{} → {}:{}",
                            app.svc.backend_name(&j.src_backend),
                            if j.src_path.is_empty() { "/" } else { &j.src_path },
                            app.svc.backend_name(&j.dst_backend),
                            if j.dst_path.is_empty() { "/" } else { &j.dst_path },
                        ))
                        .size(Type::TINY)
                        .color(pal.text_dim),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::badge(ui, pal, &j.mode, Tone::Accent);
                    if j.last_run > 0 {
                        widgets::badge(
                            ui,
                            pal,
                            if j.last_ok { "last run ok" } else { "last run failed" },
                            if j.last_ok { Tone::Ok } else { Tone::Err },
                        );
                    }
                    if !j.enabled {
                        widgets::badge(ui, pal, "disabled", Tone::Neutral);
                    }
                });
            });

            if !j.schedule.is_empty() {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    Icon::Clock.show(ui, 11.0, pal.text_faint);
                    ui.label(
                        RichText::new(format!(
                            "{}{}",
                            j.schedule,
                            j.next_run
                                .map(|n| format!(
                                    " · next {}",
                                    omni_core::fmt::when(n, omni_core::paths::now_unix())
                                ))
                                .unwrap_or_default()
                        ))
                        .size(Type::TINY)
                        .color(pal.text_faint),
                    );
                });
            }

            if let Some(p) = j.progress {
                ui.add_space(Space::XS);
                let text = if p.fraction >= 0.0 {
                    format!("{:.0}%", p.fraction * 100.0)
                } else {
                    format!("{} files", p.done)
                };
                ui.add(egui::ProgressBar::new(p.fraction.max(0.0)).desired_width(240.0).text(text));
                if p.rate_bps > 0 {
                    ui.label(
                        RichText::new(format!(
                            "{} · {} left",
                            omni_core::fmt::rate(p.rate_bps),
                            p.eta_secs.map(omni_core::fmt::duration).unwrap_or_default()
                        ))
                        .size(Type::TINY)
                        .color(pal.text_dim),
                    );
                }
            } else if !j.last_message.is_empty() {
                ui.add_space(3.0);
                ui.label(
                    RichText::new(omni_core::fmt::middle_truncate(&j.last_message, 70))
                        .size(Type::TINY)
                        .color(if j.last_ok { pal.text_faint } else { pal.err }),
                );
            }

            ui.add_space(Space::SM);
            ui.horizontal(|ui| {
                if j.running {
                    if widgets::button(ui, pal, "Cancel", Btn::Danger, Some(Icon::Stop)).clicked() {
                        cancel = Some(j.id.clone());
                    }
                } else {
                    if widgets::button(ui, pal, "Run now", Btn::Quiet, Some(Icon::Play)).clicked() {
                        run = Some((j.id.clone(), false));
                    }
                    if widgets::button(ui, pal, "Dry run", Btn::Ghost, Some(Icon::Eye)).clicked() {
                        run = Some((j.id.clone(), true));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::Trash)).clicked() {
                        delete = Some((j.id.clone(), j.name.clone()));
                    }
                });
            });
        });
        ui.add_space(Space::SM);
    }

    if let Some((id, dry)) = run {
        match app.svc.run_job(&id, dry) {
            Ok(_) => {
                app.banner = Some((
                    if dry { "Dry run started" } else { "Job started" }.into(),
                    Tone::Info,
                ));
                app.load_jobs();
            }
            Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
        }
    }
    if let Some(id) = cancel {
        app.svc.cancel_job(&id);
        app.banner = Some(("Job cancelled".into(), Tone::Info));
        app.load_jobs();
    }
    if let Some((id, name)) = delete {
        app.dialog = Dialog::Confirm(crate::state::ConfirmState {
            title: format!("Delete job '{name}'?"),
            body: "The files already copied stay where they are. Only the job is removed.".into(),
            danger: true,
            command: Some(omni_server::dto::Command::DeleteJob { id }),
        });
    }
}

fn modes_legend(ui: &mut Ui, pal: &Palette) {
    Card::new()
        .title("Modes")
        .icon(Icon::Info)
        .show(ui, pal, |ui| {
            for (name, what) in [
                ("Copy", "adds new files; never deletes"),
                ("Mirror", "makes the destination an exact copy, deleting extras"),
                ("Two-way", "newest wins on both sides; deletes propagate"),
                ("Incremental", "only files newer than the last run"),
                ("Backup", "copy, keeping the destination's history"),
            ] {
                ui.horizontal(|ui| {
                    widgets::badge(ui, pal, name, Tone::Accent);
                    ui.label(RichText::new(what).size(Type::TINY).color(pal.text_dim));
                });
            }
        });
}
