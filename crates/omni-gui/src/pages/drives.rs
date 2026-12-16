//! "Drives": every backend you have added, as a grid of cards.

use crate::state::{App, Dialog, Load};
use crate::theme::{self, Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Card, Icon};
use egui::{Align, Layout, RichText, Sense, Ui, Vec2};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "{} backend(s) · {} online",
                app.backends.len(),
                app.backends.iter().filter(|b| b.online).count()
            ))
            .size(Type::SMALL)
            .color(pal.text_dim),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "Add backend", Btn::Primary, Some(Icon::Plus)).clicked() {
                app.dialog = Dialog::AddBackend(Default::default());
            }
            if widgets::button(ui, pal, "Refresh all", Btn::Quiet, Some(Icon::Refresh)).clicked() {
                app.refresh_all();
            }
        });
    });
    ui.add_space(Space::MD);

    if app.backends.is_empty() {
        Card::new().show(ui, pal, |ui| {
            widgets::empty(
                ui,
                pal,
                Icon::Cloud,
                "No backends yet",
                "Add a cloud account, a server (WebDAV/SFTP/FTP/S3) or a local folder. \
                 OmniDrive then treats them all the same way.",
            );
            ui.vertical_centered(|ui| {
                if widgets::button(ui, pal, "Add your first backend", Btn::Primary, Some(Icon::Plus))
                    .clicked()
                {
                    app.dialog = Dialog::AddBackend(Default::default());
                }
            });
        });
        return;
    }

    // Responsive grid: as many columns as fit, at least one.
    let usable = ui.available_width();
    let cols = if usable > 1100.0 {
        3
    } else if usable > 720.0 {
        2
    } else {
        1
    };
    let gap = Space::MD;
    let card_w = (usable - gap * (cols as f32 - 1.0)) / cols as f32;

    let backends = app.backends.clone();
    let mut action: Option<Action> = None;

    let mut i = 0usize;
    while i < backends.len() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for _ in 0..cols {
                if i >= backends.len() {
                    break;
                }
                let b = &backends[i];
                ui.allocate_ui(Vec2::new(card_w, 0.0), |ui| {
                    ui.set_width(card_w);
                    if let Some(a) = backend_card(ui, pal, b) {
                        action = Some(a);
                    }
                });
                i += 1;
            }
        });
        ui.add_space(gap);
    }

    match action {
        Some(Action::Open(id)) => app.open_backend(&id),
        Some(Action::Test(id)) => match app.svc.probe(&id) {
            Ok(d) => app.banner = Some((
                format!("{} answered in {} ms", app.svc.backend_name(&id), d.as_millis()),
                Tone::Ok,
            )),
            Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
        },
        Some(Action::Remove(id)) => {
            let name = app.svc.backend_name(&id);
            app.dialog = Dialog::Confirm(crate::state::ConfirmState {
                title: format!("Remove {name}?"),
                body: "The files stay where they are. Only the connection and its stored \
                       credentials are removed from OmniDrive."
                    .into(),
                danger: true,
                command: None,
            });
            app.pending_remove_backend = Some(id);
        }
        None => {}
    }
}

enum Action {
    Open(String),
    Test(String),
    Remove(String),
}

fn backend_card(ui: &mut Ui, pal: &Palette, b: &omni_server::dto::BackendDto) -> Option<Action> {
    let mut act = None;
    let color = if b.online {
        theme::kind_color(pal, b.kind)
    } else {
        pal.err
    };
    Card::new()
        .show(ui, pal, |ui| {
            ui.horizontal(|ui| {
                Icon::Cloud.show(ui, 16.0, color);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(omni_core::fmt::middle_truncate(&b.name, 26))
                            .size(Type::BODY)
                            .strong()
                            .color(pal.text),
                    );
                    ui.label(
                        RichText::new(b.kind.label())
                            .size(Type::TINY)
                            .color(pal.text_faint),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if b.online {
                        widgets::badge(ui, pal, &format!("{} ms", b.latency_ms), Tone::Ok);
                    } else {
                        widgets::badge(ui, pal, "offline", Tone::Err);
                    }
                });
            });
            ui.add_space(Space::SM);

            match b.space {
                Some(s) if s.total > 0 => {
                    let frac = s.used as f32 / s.total as f32;
                    let tone = if frac > 0.92 {
                        Tone::Err
                    } else if frac > 0.8 {
                        Tone::Warn
                    } else {
                        Tone::Accent
                    };
                    widgets::usage_bar(ui, pal, frac, tone, 6.0);
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(format!(
                            "{} of {} used",
                            omni_core::fmt::bytes(s.used),
                            omni_core::fmt::bytes(s.total)
                        ))
                        .size(Type::TINY)
                        .color(pal.text_dim),
                    );
                }
                Some(s) => {
                    ui.label(
                        RichText::new(format!("{} free", omni_core::fmt::bytes(s.free)))
                            .size(Type::TINY)
                            .color(pal.text_dim),
                    );
                }
                None => {
                    ui.label(
                        RichText::new("no quota reported")
                            .size(Type::TINY)
                            .color(pal.text_faint),
                    );
                }
            }

            // Only the interesting capabilities, as small chips.
            ui.add_space(Space::XS);
            ui.horizontal_wrapped(|ui| {
                if b.read_only {
                    widgets::badge(ui, pal, "read-only", Tone::Warn);
                }
                if b.caps.server_side_copy {
                    widgets::badge(ui, pal, "server-side copy", Tone::Info);
                }
                if !b.caps.empty_dirs {
                    widgets::badge(ui, pal, "no empty folders", Tone::Neutral);
                }
                if b.caps.rate_limited {
                    widgets::badge(ui, pal, "rate limited", Tone::Neutral);
                }
                if b.caps.reports_quota {
                    widgets::badge(ui, pal, "quota", Tone::Neutral);
                }
            });

            if let Some(err) = &b.error {
                ui.add_space(Space::XS);
                ui.label(
                    RichText::new(omni_core::fmt::middle_truncate(err, 60))
                        .size(Type::TINY)
                        .color(pal.err),
                );
            }

            ui.add_space(Space::SM);
            ui.horizontal_centered(|ui| {
                if widgets::button(ui, pal, "Open", Btn::Quiet, Some(Icon::Folder)).clicked() {
                    act = Some(Action::Open(b.id.clone()));
                }
                if widgets::button(ui, pal, "Test", Btn::Ghost, Some(Icon::Wifi)).clicked() {
                    act = Some(Action::Test(b.id.clone()));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::Trash)).clicked() {
                        act = Some(Action::Remove(b.id.clone()));
                    }
                });
            });
        });
    let _ = Sense::hover();
    let _ = Load::Idle;
    act
}
