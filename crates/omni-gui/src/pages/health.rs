//! Disk health: SMART, surface scans and a verdict per disk.

use crate::state::{App, Load};
use crate::theme::{Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Card, Icon};
use egui::{Align, Layout, RichText, Ui, Vec2};

pub fn draw(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let info = app.svc.info();
    if !info.smartctl_available {
        egui::Frame::new()
            .fill(pal.warn.gamma_multiply(0.12))
            .stroke(egui::Stroke::new(1.0, pal.warn.gamma_multiply(0.4)))
            .corner_radius(egui::CornerRadius::same(Space::RADIUS_SM))
            .inner_margin(egui::Margin::symmetric(11, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    Icon::Warn.show(ui, 15.0, pal.warn);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("SMART data is unavailable")
                                .size(Type::SMALL)
                                .strong()
                                .color(pal.text),
                        );
                        ui.label(
                            RichText::new(smart_hint())
                                .size(Type::TINY)
                                .color(pal.text_dim),
                        );
                        ui.label(
                            RichText::new(
                                "Without SMART a disk's health is reported as unknown, never as healthy.",
                            )
                            .size(Type::TINY)
                            .color(pal.text_faint),
                        );
                    });
                });
            });
        ui.add_space(Space::MD);
    }

    if app.disks_load == Load::Busy && app.disks.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(20.0).color(pal.accent));
        });
        return;
    }

    // A verdict banner for anything that needs action.
    let failing: Vec<&omni_server::dto::DiskHealthDto> = app
        .disks
        .iter()
        .filter(|d| d.verdict == "failing")
        .collect();
    let watching: Vec<&omni_server::dto::DiskHealthDto> = app
        .disks
        .iter()
        .filter(|d| d.verdict == "watch")
        .collect();
    if !failing.is_empty() || !watching.is_empty() {
        let (tone, title) = if !failing.is_empty() {
            (
                Tone::Err,
                format!(
                    "{} disk(s) are failing — move data off them now",
                    failing.len()
                ),
            )
        } else {
            (
                Tone::Warn,
                format!("{} disk(s) are worth watching", watching.len()),
            )
        };
        egui::Frame::new()
            .fill(pal.tone(tone).gamma_multiply(0.12))
            .stroke(egui::Stroke::new(1.0, pal.tone(tone).gamma_multiply(0.45)))
            .corner_radius(egui::CornerRadius::same(Space::RADIUS_SM))
            .inner_margin(egui::Margin::symmetric(11, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    Icon::Warn.show(ui, 15.0, pal.tone(tone));
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(title)
                                .size(Type::SMALL)
                                .strong()
                                .color(pal.text),
                        );
                        for d in failing.iter().chain(watching.iter()).take(3) {
                            ui.label(
                                RichText::new(format!("{} — {}", d.device, d.detail))
                                    .size(Type::TINY)
                                    .color(pal.text_dim),
                            );
                        }
                    });
                });
            });
        ui.add_space(Space::MD);
    }

    if app.disks.is_empty() {
        Card::new().show(ui, pal, |ui| {
            widgets::empty(
                ui,
                pal,
                Icon::Drive,
                "No disks found",
                "OmniDrive looks for physical disks under /dev. In a container or on a \
                 network-only setup there may be none.",
            );
        });
        return;
    }

    let disks = app.disks.clone();
    let mut scan: Option<String> = None;
    let mut cancel_scan: Option<String> = None;

    for d in &disks {
        let tone = match d.verdict.as_str() {
            "failing" => Tone::Err,
            "watch" => Tone::Warn,
            "healthy" => Tone::Ok,
            _ => Tone::Neutral,
        };
        Card::new()
            .show(ui, pal, |ui| {
                ui.horizontal(|ui| {
                    Icon::Disk.show(ui, 16.0, pal.tone(tone));
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if d.model.is_empty() {
                                &d.device
                            } else {
                                &d.model
                            })
                            .size(Type::BODY)
                            .strong()
                            .color(pal.text),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{}  {}{}",
                                d.device,
                                if d.serial.is_empty() { "" } else { "· " },
                                d.serial
                            ))
                            .size(Type::TINY)
                            .color(pal.text_faint),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        widgets::badge(ui, pal, &d.verdict, tone);
                        if let Some(h) = d.power_on_hours {
                            ui.label(
                                RichText::new(omni_core::fmt::duration(h * 3600))
                                    .size(Type::TINY)
                                    .color(pal.text_faint),
                            );
                        }
                    });
                });
                ui.add_space(Space::SM);

                // Counters that matter, side by side.
                ui.horizontal_wrapped(|ui| {
                    counter(ui, pal, "Temp", d.temperature_c.map(|t| format!("{t} °C")), d.temperature_c.map(|t| {
                        if t >= 60 { Tone::Err } else if t >= 50 { Tone::Warn } else { Tone::Ok }
                    }).unwrap_or(Tone::Neutral));
                    counter(ui, pal, "Reallocated", d.reallocated.map(|v| v.to_string()), bad(v(d.reallocated)));
                    counter(ui, pal, "Pending", d.pending.map(|v| v.to_string()), bad(v(d.pending)));
                    counter(ui, pal, "Uncorrectable", d.uncorrectable.map(|v| v.to_string()), bad(v(d.uncorrectable)));
                    if let Some(w) = d.wear_level {
                        counter(ui, pal, "Wear", Some(format!("{w}%")), if w >= 80 { Tone::Warn } else { Tone::Ok });
                    }
                });

                if !d.memberships.is_empty() {
                    ui.add_space(Space::XS);
                    ui.horizontal_wrapped(|ui| {
                        for m in &d.memberships {
                            widgets::badge(ui, pal, m, Tone::Info);
                        }
                    });
                }

                ui.add_space(Space::XS);
                ui.label(
                    RichText::new(&d.detail)
                        .size(Type::SMALL)
                        .color(if tone == Tone::Ok { pal.text_dim } else { pal.tone(tone) }),
                );
                ui.label(
                    RichText::new(&d.recommendation)
                        .size(Type::TINY)
                        .color(pal.text_faint),
                );

                ui.add_space(Space::SM);
                ui.horizontal(|ui| {
                    match d.scan_progress {
                        Some(p) => {
                            ui.add(
                                egui::ProgressBar::new(p)
                                    .desired_width(200.0)
                                    .text(format!("{:.0}%", p * 100.0)),
                            );
                            if widgets::button(ui, pal, "Cancel", Btn::Quiet, Some(Icon::Stop))
                                .clicked()
                            {
                                cancel_scan = Some(d.device.clone());
                            }
                        }
                        None => {
                            if widgets::button(ui, pal, "Surface scan", Btn::Quiet, Some(Icon::Search))
                                .clicked()
                            {
                                scan = Some(d.device.clone());
                            }
                            ui.label(
                                RichText::new(
                                    "Reads every block to catch failing regions SMART has not noticed yet.",
                                )
                                .size(Type::TINY)
                                .color(pal.text_faint),
                            );
                        }
                    }
                });
            });
        ui.add_space(Space::SM);
    }

    if let Some(device) = scan {
        match app.svc.start_surface_scan(&device) {
            Ok(_) => {
                app.banner = Some((
                    format!("Scanning {device} — this reads the whole disk and can take hours"),
                    Tone::Info,
                ));
                app.load_disks();
            }
            Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
        }
    }
    if let Some(device) = cancel_scan {
        app.svc.cancel_surface_scan(&device);
        app.banner = Some((format!("Scan of {device} cancelled"), Tone::Info));
    }
    let _ = Vec2::ZERO;
}

fn v(x: Option<u64>) -> u64 {
    x.unwrap_or(0)
}

fn bad(n: u64) -> Tone {
    if n > 0 {
        Tone::Err
    } else {
        Tone::Ok
    }
}

fn counter(ui: &mut Ui, pal: &Palette, label: &str, value: Option<String>, tone: Tone) {
    egui::Frame::new()
        .fill(pal.bg_sunken)
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(label)
                        .size(9.5)
                        .color(pal.text_faint)
                        .strong(),
                );
                ui.label(
                    RichText::new(value.unwrap_or_else(|| "—".into()))
                        .size(Type::SMALL)
                        .color(pal.tone(tone)),
                );
            });
        });
}

fn smart_hint() -> String {
    if cfg!(windows) {
        "Install smartmontools and run OmniDrive as administrator to read SMART.".into()
    } else if cfg!(target_os = "macos") {
        "Install smartmontools: brew install smartmontools".into()
    } else {
        "Install smartmontools: sudo apt install smartmontools".into()
    }
}
