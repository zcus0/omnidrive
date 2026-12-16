//! "Mounts": cloud folders as real drives.

use crate::state::{App, Dialog, Load, MountState};
use crate::theme::{Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Card, Icon};
use egui::{Align, Layout, RichText, Ui};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let info = app.svc.info();
    if !info.fuse_available {
        egui::Frame::new()
            .fill(pal.warn.gamma_multiply(0.12))
            .stroke(egui::Stroke::new(1.0, pal.warn.gamma_multiply(0.4)))
            .corner_radius(egui::CornerRadius::same(Space::RADIUS_SM))
            .inner_margin(egui::Margin::symmetric(11, 8))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    Icon::Warn.show(ui, 15.0, pal.warn);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("This machine cannot mount filesystems right now")
                                .size(Type::SMALL)
                                .strong()
                                .color(pal.text),
                        );
                        ui.label(
                            RichText::new(mount_hint())
                                .size(Type::TINY)
                                .color(pal.text_dim),
                        );
                    });
                });
            });
        ui.add_space(Space::MD);
    }

    mount_form(app, ui, pal);
    ui.add_space(Space::MD);
    table(app, ui, pal);
}

fn mount_hint() -> String {
    if cfg!(windows) {
        "Mounting on Windows needs WinFsp: https://winfsp.dev/rel/. Everything else works without it."
            .into()
    } else if cfg!(target_os = "macos") {
        "Mounting on macOS needs macFUSE: https://macfuse.github.io".into()
    } else {
        "On Linux this needs /dev/fuse and fusermount3: sudo apt install fuse3".into()
    }
}

fn mount_form(app: &mut App, ui: &mut Ui, pal: &Palette) {
    Card::new()
        .title("Mount a folder")
        .icon(Icon::Mount)
        .show(ui, pal, |ui| {
            let options = app.backend_options();
            let mut backend = app
                .mount_draft
                .get_or_insert_with(MountDraft::default)
                .backend
                .clone();
            if backend.is_empty() {
                if let Some((id, _)) = options.first() {
                    backend = id.clone();
                }
            }

            ui.horizontal_centered(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() * 0.32);
                    ui.label(RichText::new("Backend").size(Type::TINY).color(pal.text_dim));
                    let label = options
                        .iter()
                        .find(|(id, _)| id == &backend)
                        .map(|(_, n)| n.clone())
                        .unwrap_or_else(|| "pick one".into());
                    egui::ComboBox::from_id_salt("mount-backend")
                        .selected_text(label)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for (id, name) in &options {
                                ui.selectable_value(&mut backend, id.clone(), name);
                            }
                        });
                });
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width() * 0.32);
                    ui.label(RichText::new("Folder inside").size(Type::TINY).color(pal.text_dim));
                    let mut path = app
                        .mount_draft
                        .as_ref()
                        .map(|d| d.path.clone())
                        .unwrap_or_default();
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut path)
                                .hint_text("photos/2019")
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        if let Some(d) = app.mount_draft.as_mut() {
                            d.path = path;
                        }
                    }
                });
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Mount at").size(Type::TINY).color(pal.text_dim));
                    let mut mp = app
                        .mount_draft
                        .as_ref()
                        .map(|d| d.mountpoint.clone())
                        .unwrap_or_default();
                    if mp.is_empty() {
                        mp = suggest_mountpoint(&app.backend_options(), &backend);
                    }
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut mp)
                                .hint_text("/home/you/omnimount/drive")
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        if let Some(d) = app.mount_draft.as_mut() {
                            d.mountpoint = mp;
                        }
                    }
                });
            });

            let d0 = app.mount_draft.get_or_insert_with(MountDraft::default);
            d0.backend = backend;
            let mut read_only = d0.read_only;
            let mut persist = d0.persist;
            ui.add_space(Space::XS);
            ui.horizontal_centered(|ui| {
                if ui.checkbox(&mut read_only, "Read-only").changed() {
                    if let Some(d) = app.mount_draft.as_mut() {
                        d.read_only = read_only;
                    }
                }
                if ui.checkbox(&mut persist, "Remount at startup").changed() {
                    if let Some(d) = app.mount_draft.as_mut() {
                        d.persist = persist;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::button(ui, pal, "Mount", Btn::Primary, Some(Icon::Mount)).clicked() {
                        let d = app.mount_draft.clone().unwrap_or_default();
                        if d.backend.is_empty() {
                            app.banner = Some(("Pick a backend first".into(), Tone::Warn));
                        } else {
                            match app.svc.mount(
                                &d.backend,
                                &d.path,
                                &d.mountpoint,
                                d.read_only,
                                d.persist,
                            ) {
                                Ok(_) => {
                                    app.banner =
                                        Some((format!("Mounted at {}", d.mountpoint), Tone::Ok));
                                    app.load_mounts();
                                }
                                Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                            }
                        }
                    }
                });
            });
            ui.label(
                RichText::new(
                    "A mounted folder appears as a normal drive: open a file in any program, \
                     save, and the change goes straight to the cloud.",
                )
                .size(Type::TINY)
                .color(pal.text_faint),
            );
        });
}

fn suggest_mountpoint(_options: &[(String, String)], backend: &str) -> String {
    if cfg!(windows) {
        for c in 'O'..='Z' {
            if !std::path::Path::new(&format!("{c}:\\")).exists() {
                return format!("{c}:");
            }
        }
        "O:".into()
    } else {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        format!("{home}/omnimount/{backend}")
    }
}

#[derive(Clone, Default)]
pub struct MountDraft {
    pub backend: String,
    pub path: String,
    pub mountpoint: String,
    pub read_only: bool,
    pub persist: bool,
}

fn table(app: &mut App, ui: &mut Ui, pal: &Palette) {
    if app.mounts_load == Load::Busy && app.mounts.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(18.0).color(pal.accent));
        });
        return;
    }
    let mounts = app.mounts.clone();
    let mut unmount: Option<String> = None;

    Card::new()
        .title("Active mounts")
        .icon(Icon::Drive)
        .show(ui, pal, |ui| {
            if mounts.is_empty() {
                widgets::empty(
                    ui,
                    pal,
                    Icon::Mount,
                    "Nothing mounted",
                    "Mount a cloud folder above and it will appear in your file manager.",
                );
                return;
            }
            egui::Grid::new("mounts")
                .num_columns(5)
                .spacing([14.0, 7.0])
                .striped(true)
                .show(ui, |ui| {
                    for h in ["Mount point", "Backend", "Mode", "Started", ""] {
                        ui.label(
                            RichText::new(h)
                                .size(Type::TINY)
                                .color(pal.text_faint)
                                .strong(),
                        );
                    }
                    ui.end_row();

                    for m in &mounts {
                        ui.vertical(|ui| {
                            ui.horizontal_centered(|ui| {
                                Icon::Drive.show(
                                    ui,
                                    12.0,
                                    if m.mounted { pal.ok } else { pal.text_faint },
                                );
                                ui.label(
                                    RichText::new(omni_core::fmt::middle_truncate(&m.mountpoint, 34))
                                        .size(Type::SMALL)
                                        .color(pal.text),
                                );
                            });
                            if let Some(e) = &m.error {
                                ui.label(RichText::new(e).size(Type::TINY).color(pal.err));
                            }
                        });
                        ui.label(
                            RichText::new(format!("{}:{}", m.backend_name, m.remote_path))
                                .size(Type::TINY)
                                .color(pal.text_dim),
                        );
                        ui.horizontal_centered(|ui| {
                            if m.read_only {
                                widgets::badge(ui, pal, "read-only", Tone::Warn);
                            } else {
                                widgets::badge(ui, pal, "read-write", Tone::Ok);
                            }
                            if m.persist {
                                widgets::badge(ui, pal, "persistent", Tone::Info);
                            }
                        });
                        ui.label(
                            RichText::new(omni_core::fmt::when(
                                m.started,
                                omni_core::paths::now_unix(),
                            ))
                            .size(Type::TINY)
                            .color(pal.text_faint),
                        );
                        ui.horizontal_centered(|ui| {
                            if widgets::button(ui, pal, "Unmount", Btn::Quiet, Some(Icon::Close))
                                .clicked()
                            {
                                unmount = Some(m.id.clone());
                            }
                        });
                        ui.end_row();
                    }
                });
        });

    if let Some(id) = unmount {
        match app.svc.unmount(&id) {
            Ok(_) => {
                app.banner = Some(("Unmounted".into(), Tone::Ok));
                app.load_mounts();
            }
            Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
        }
    }
    let _ = (Dialog::None, MountState::default());
}
