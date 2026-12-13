//! The application shell: window, sidebar, top bar, status bar, command line
//! and the event pump that keeps the UI live while workers run.

use crate::pages;
use crate::state::App;
use crate::theme::{self, Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Icon};
use egui::{
    Align, Context, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2,
};

/// Where the user is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Dashboard,
    Drives,
    Explorer,
    Pools,
    Cluster,
    Mounts,
    Analyze,
    Sync,
    Health,
    Settings,
}

impl Tab {
    pub const ALL: [Tab; 10] = [
        Tab::Dashboard,
        Tab::Drives,
        Tab::Explorer,
        Tab::Pools,
        Tab::Cluster,
        Tab::Mounts,
        Tab::Analyze,
        Tab::Sync,
        Tab::Health,
        Tab::Settings,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Dashboard => "Dashboard",
            Tab::Drives => "Drives",
            Tab::Explorer => "Explorer",
            Tab::Pools => "Drive pool",
            Tab::Cluster => "Cloud cluster",
            Tab::Mounts => "Mounts",
            Tab::Analyze => "Analyzer",
            Tab::Sync => "Sync",
            Tab::Health => "Disk health",
            Tab::Settings => "Settings",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Tab::Dashboard => Icon::Dashboard,
            Tab::Drives => Icon::Cloud,
            Tab::Explorer => Icon::Folder,
            Tab::Pools => Icon::Pool,
            Tab::Cluster => Icon::Cluster,
            Tab::Mounts => Icon::Mount,
            Tab::Analyze => Icon::Chart,
            Tab::Sync => Icon::Sync,
            Tab::Health => Icon::Health,
            Tab::Settings => Icon::Settings,
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tab::Dashboard => "One screen for capacity, activity and alerts",
            Tab::Drives => "Every account, server and folder you have added",
            Tab::Explorer => "Two panes, any backend on each side",
            Tab::Pools => "Many disks as one volume, with duplication",
            Tab::Cluster => "Many cloud accounts as one volume",
            Tab::Mounts => "Cloud folders as real drives",
            Tab::Analyze => "What is using your space, and what is duplicated",
            Tab::Sync => "Scheduled and on-demand copying",
            Tab::Health => "SMART, surface scans and disk verdicts",
            Tab::Settings => "Transfers, cache, appearance",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Tab::Dashboard => "dashboard",
            Tab::Drives => "drives",
            Tab::Explorer => "explorer",
            Tab::Pools => "pools",
            Tab::Cluster => "cluster",
            Tab::Mounts => "mounts",
            Tab::Analyze => "analyze",
            Tab::Sync => "sync",
            Tab::Health => "health",
            Tab::Settings => "settings",
        }
    }

    pub fn from_key(s: &str) -> Tab {
        Tab::ALL
            .into_iter()
            .find(|t| t.key() == s)
            .unwrap_or(Tab::Dashboard)
    }
}

/// Persistent-but-not-saved UI state.
pub struct Shell {
    pub tab: Tab,
    pub sidebar_open: bool,
    pub search_open: bool,
    pub search: String,
    pub cmd_open: bool,
    pub cmd: String,
    pub toasts: Vec<Toast>,
    /// Navigator history for the Explorer.
    pub nav_stack: Vec<Tab>,
}

pub struct Toast {
    pub text: String,
    pub tone: Tone,
    pub born: f64,
    pub ttl: f32,
    pub action: Option<ToastAction>,
}

/// What a toast offers when clicked: a label and the work to do.
pub type ToastAction = (&'static str, Box<dyn FnOnce()>);


impl Shell {
    pub fn new(tab: Tab) -> Self {
        Self {
            tab,
            sidebar_open: true,
            search_open: false,
            search: String::new(),
            cmd_open: false,
            cmd: String::new(),
            toasts: Vec::new(),
            nav_stack: Vec::new(),
        }
    }

    pub fn toast(&mut self, now: f64, tone: Tone, text: impl Into<String>) {
        self.toasts.push(Toast {
            text: text.into(),
            tone,
            born: now,
            ttl: 5.0,
            action: None,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn prune_toasts(&mut self, now: f64) {
        self.toasts.retain(|t| (now - t.born) < t.ttl as f64);
    }
}

/// Draw the whole window.
pub fn draw(app: &mut App, ui: &mut Ui) {
    let pal = app.palette();
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    app.shell.prune_toasts(now);

    keyboard(app, &ctx);

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(pal.bg))
        .show(ui, |root| {
            egui::Panel::top("topbar")
                .exact_size(Space::TOPBAR_H)
                .frame(
                    egui::Frame::new()
                        .fill(pal.panel)
                        .inner_margin(Margin::symmetric(14, 0)),
                )
                .show(root, |ui| top_bar(app, ui, &pal));

            egui::Panel::bottom("statusbar")
                .exact_size(26.0)
                .frame(
                    egui::Frame::new()
                        .fill(pal.panel)
                        .inner_margin(Margin::symmetric(12, 0)),
                )
                .show(root, |ui| status_bar(app, ui, &pal));

            if app.shell.sidebar_open {
                egui::Panel::left("sidebar")
                    .exact_size(Space::SIDEBAR_W)
                    .resizable(false)
                    .frame(
                        egui::Frame::new()
                            .fill(pal.bg)
                            .inner_margin(Margin::symmetric(8, 8)),
                    )
                    .show(root, |ui| sidebar(app, ui, &pal));
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(pal.bg).inner_margin(Margin::same(16)))
                .show(root, |ui| {
                    pages::draw(app, ui, &pal);
                });
        });

    if app.shell.cmd_open {
        ui.ctx().request_repaint();
    }
    command_palette(app, &ctx, &pal);
    toasts(app, &ctx, &pal);

    // Keep the frame clock moving while jobs run so progress bars animate.
    if app.busy() || !app.shell.toasts.is_empty() {
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
    }
}

fn keyboard(app: &mut App, ctx: &Context) {
    let (cmd_k, search_f, esc) = ctx.input(|i| {
        (
            i.modifiers.command && i.key_pressed(egui::Key::K),
            i.modifiers.command && i.key_pressed(egui::Key::F),
            i.key_pressed(egui::Key::Escape),
        )
    });
    if cmd_k {
        app.shell.cmd_open = true;
        app.shell.cmd.clear();
    }
    if search_f {
        app.shell.search_open = true;
    }
    if esc {
        app.shell.cmd_open = false;
        app.shell.search_open = false;
    }
}

fn top_bar(app: &mut App, ui: &mut Ui, pal: &Palette) {
    ui.horizontal_centered(|ui| {
        if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::Menu)).clicked() {
            app.shell.sidebar_open = !app.shell.sidebar_open;
        }
        ui.add_space(Space::XS);
        ui.label(
            RichText::new("OmniDrive")
                .size(Type::H2)
                .strong()
                .color(pal.text),
        );
        ui.add_space(2.0);
        widgets::badge(ui, pal, omni_core::VERSION, Tone::Neutral);

        ui.add_space(Space::LG);

        // Breadcrumb-ish current location.
        ui.label(
            RichText::new(app.shell.tab.title())
                .size(Type::SMALL)
                .color(pal.text_dim),
        );

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // Command palette
            if widgets::button(ui, pal, "Commands", Btn::Ghost, Some(Icon::ChevronDown)).clicked() {
                app.shell.cmd_open = !app.shell.cmd_open;
            }
            ui.add_space(Space::XS);

            // Global search
            let w = 240.0;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
            let hovered = resp.hovered();
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(Space::RADIUS_SM),
                if hovered { pal.bg_raised } else { pal.bg_sunken },
            );
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(Space::RADIUS_SM),
                Stroke::new(1.0, pal.border),
                egui::StrokeKind::Inside,
            );
            let mut inner = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect.shrink2(Vec2::new(8.0, 0.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            Icon::Search.show(&mut inner, 13.0, pal.text_faint);
            inner.add_space(6.0);
            if app.shell.search_open {
                let r = inner.add(
                    egui::TextEdit::singleline(&mut app.shell.search)
                        .frame(egui::Frame::NONE)
                        .hint_text("Search everything…")
                        .desired_width(w - 60.0),
                );
                r.request_focus();
            } else {
                inner.label(
                    RichText::new("Search everything…")
                        .size(Type::SMALL)
                        .color(pal.text_faint),
                );
            }
            if resp.clicked() {
                app.shell.search_open = true;
            }

            ui.add_space(Space::MD);
            // Activity indicator
            if app.busy() {
                ui.add(egui::Spinner::new().size(15.0).color(pal.accent));
            } else {
                Icon::Wifi.show(ui, 15.0, pal.ok);
            }
            ui.add_space(Space::XS);
            // Theme toggle
            if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::Eye)).clicked() {
                app.toggle_theme();
            }
        });
    });
}

fn status_bar(app: &App, ui: &mut Ui, pal: &Palette) {
    ui.horizontal_centered(|ui| {
        let running = app.running_jobs();
        if running.is_empty() {
            ui.label(
                RichText::new("Idle")
                    .size(Type::TINY)
                    .color(pal.text_faint),
            );
        } else {
            ui.add(egui::Spinner::new().size(11.0).color(pal.accent));
            ui.label(
                RichText::new(format!(
                    "{} · {}",
                    running.len(),
                    running.first().cloned().unwrap_or_default()
                ))
                .size(Type::TINY)
                .color(pal.text_dim),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!(
                    "{} backends · {} mounts",
                    app.backend_count(),
                    app.mount_count()
                ))
                .size(Type::TINY)
                .color(pal.text_faint),
            );
            ui.add_space(Space::MD);
            ui.label(
                RichText::new(format!("cache {}", app.cache_summary()))
                    .size(Type::TINY)
                    .color(pal.text_faint),
            );
        });
    });
}

fn sidebar(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let nav = |ui: &mut Ui, app: &mut App, tab: Tab| {
        let badge = app.tab_badge(tab);
        if widgets::nav_item(
            ui,
            pal,
            tab.icon(),
            tab.title(),
            app.shell.tab == tab,
            badge.as_deref(),
        )
        .clicked()
        {
            app.go(tab);
        }
    };

    nav(ui, app, Tab::Dashboard);
    nav(ui, app, Tab::Drives);
    ui.add_space(Space::SM);
    widgets::section(ui, pal, "Aggregate");
    nav(ui, app, Tab::Pools);
    nav(ui, app, Tab::Cluster);
    nav(ui, app, Tab::Mounts);
    ui.add_space(Space::SM);
    widgets::section(ui, pal, "Work");
    nav(ui, app, Tab::Explorer);
    nav(ui, app, Tab::Sync);
    nav(ui, app, Tab::Analyze);
    ui.add_space(Space::SM);
    widgets::section(ui, pal, "Machine");
    nav(ui, app, Tab::Health);
    nav(ui, app, Tab::Settings);

    // Backend list at the bottom of the sidebar, as quick jump targets.
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.add_space(Space::XS);
        let backends = app.backend_summaries();
        if !backends.is_empty() {
            ui.label(
                RichText::new("BACKENDS")
                    .size(Type::TINY)
                    .color(pal.text_faint)
                    .strong(),
            );
            for (id, name, kind, online) in backends.into_iter().take(6) {
                let color = if online {
                    theme::kind_color(pal, kind)
                } else {
                    pal.err
                };
                let resp = ui.horizontal(|ui| {
                    Icon::Cloud.show(ui, 12.0, color);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(omni_core::fmt::middle_truncate(&name, 22))
                            .size(Type::SMALL)
                            .color(pal.text_dim),
                    );
                });
                if resp.response.interact(Sense::click()).clicked() {
                    app.open_backend(&id);
                }
            }
        }
    });
}

fn toasts(app: &mut App, ctx: &Context, pal: &Palette) {
    let now = ctx.input(|i| i.time);
    let toasts: Vec<(String, Tone)> = app
        .shell
        .toasts
        .iter()
        .map(|t| (t.text.clone(), t.tone))
        .collect();
    if toasts.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("toasts"))
        .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -34.0))
        .interactable(false)
        .show(ctx, |ui| {
            for (i, (text, tone)) in toasts.iter().enumerate() {
                let age = app
                    .shell
                    .toasts
                    .get(i)
                    .map(|t| now - t.born)
                    .unwrap_or(0.0);
                let ttl = app.shell.toasts.get(i).map(|t| t.ttl).unwrap_or(5.0);
                let fade = ((ttl as f64 - age) / 0.6).clamp(0.0, 1.0) as f32;
                if fade <= 0.0 {
                    continue;
                }
                egui::Frame::new()
                    .fill(pal.bg_raised.gamma_multiply(fade))
                    .stroke(Stroke::new(1.0, pal.tone(*tone).gamma_multiply(fade * 0.7)))
                    .corner_radius(CornerRadius::same(Space::RADIUS))
                    .inner_margin(Margin::symmetric(12, 8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 4],
                        blur: 16,
                        spread: 0,
                        color: pal.shadow,
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let ic = match tone {
                                Tone::Ok => Icon::Check,
                                Tone::Err => Icon::Error,
                                Tone::Warn => Icon::Warn,
                                Tone::Info => Icon::Info,
                                _ => Icon::Info,
                            };
                            ic.show(ui, 14.0, pal.tone(*tone).gamma_multiply(fade));
                            ui.label(
                                RichText::new(text)
                                    .size(Type::SMALL)
                                    .color(pal.text.gamma_multiply(fade)),
                            );
                        });
                    });
            }
        });
}

/// Ctrl/Cmd-K command list.
fn command_palette(app: &mut App, ctx: &Context, pal: &Palette) {
    if !app.shell.cmd_open {
        return;
    }
    let mut close = false;
    egui::Window::new("commands")
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 90.0))
        .fixed_size(Vec2::new(520.0, 0.0))
        .frame(
            egui::Frame::new()
                .fill(pal.bg_raised)
                .stroke(Stroke::new(1.0, pal.border_strong))
                .corner_radius(CornerRadius::same(Space::RADIUS))
                .inner_margin(Margin::same(10)),
        )
        .show(ctx, |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut app.shell.cmd)
                    .frame(egui::Frame::NONE)
                    .hint_text("Type a command or a page name…")
                    .desired_width(f32::INFINITY),
            );
            r.request_focus();
            ui.add_space(6.0);
            let q = app.shell.cmd.to_ascii_lowercase();
            let mut shown = 0;
            for tab in Tab::ALL {
                if !q.is_empty() && !tab.title().to_ascii_lowercase().contains(&q) {
                    continue;
                }
                if widgets::nav_item(ui, pal, tab.icon(), tab.title(), false, None).clicked() {
                    app.go(tab);
                    close = true;
                }
                ui.label(
                    RichText::new(format!("  {}", tab.hint()))
                        .size(Type::TINY)
                        .color(pal.text_faint),
                );
                shown += 1;
                if shown > 8 {
                    break;
                }
            }
            if q.is_empty() {
                widgets::divider(ui, pal);
                for (label, key) in [
                    ("New pool", "P"),
                    ("Add backend", "N"),
                    ("Start sync", "S"),
                    ("Refresh all", "R"),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label).size(Type::SMALL).color(pal.text_dim));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            widgets::badge(ui, pal, key, Tone::Neutral);
                        });
                    });
                }
            }
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
        close = true;
    }
    if close {
        app.shell.cmd_open = false;
        app.shell.cmd.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_keys_roundtrip() {
        for t in Tab::ALL {
            assert_eq!(Tab::from_key(t.key()), t);
        }
        assert_eq!(Tab::from_key("nonsense"), Tab::Dashboard);
    }

    #[test]
    fn every_tab_has_a_title_icon_and_hint() {
        for t in Tab::ALL {
            assert!(!t.title().is_empty());
            assert!(!t.hint().is_empty());
        }
    }
}
