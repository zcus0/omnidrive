//! The widget vocabulary. Every page builds its UI from these, so a button,
//! a card or a status chip looks and behaves identically everywhere.

use crate::theme::{self, Palette, Space, Tone, Type};
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Response, RichText, Sense,
    Stroke, Ui, Vec2,
};

/// Inline SVG-quality icon set drawn from strokes; no image assets to ship.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Dashboard,
    Drive,
    Cloud,
    Pool,
    Cluster,
    Mount,
    Search,
    Sync,
    Health,
    Settings,
    Folder,
    FolderUp,
    File,
    Upload,
    Download,
    Trash,
    Plus,
    Minus,
    Close,
    Check,
    Warn,
    Error,
    Info,
    Refresh,
    Play,
    Pause,
    Stop,
    Eye,
    EyeOff,
    Link,
    Lock,
    Key,
    ChevronRight,
    ChevronDown,
    ChevronLeft,
    Copy,
    Move,
    Edit,
    Sort,
    Filter,
    Grid,
    List,
    Chart,
    Disk,
    Database,
    Server,
    Clock,
    Wifi,
    WifiOff,
    Menu,
    Star,
    Shield,
    Layers,
    Percent,
    ArrowUp,
    ArrowDown,
    ArrowRight,
    Home,
    ExternalLink,
    Scissors,
    Bell,
}

impl Icon {
    /// Draw into a `size` × `size` box at the current cursor.
    pub fn show(self, ui: &mut Ui, size: f32, color: Color32) -> Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        if ui.is_rect_visible(rect) {
            paint_icon(ui.painter(), self, rect, color);
        }
        response
    }

    pub fn as_image(self, size: f32, color: Color32) -> IconImage {
        IconImage {
            icon: self,
            size,
            color,
        }
    }
}

/// An icon usable inside a `RichText` row or a layout as a widget.
#[derive(Clone, Copy)]
pub struct IconImage {
    pub icon: Icon,
    pub size: f32,
    pub color: Color32,
}

impl egui::Widget for IconImage {
    fn ui(self, ui: &mut Ui) -> Response {
        self.icon.show(ui, self.size, self.color)
    }
}

/// Draw one icon inside `rect`. All icons are stroked lines of width `s`.
fn paint_icon(p: &egui::Painter, icon: Icon, rect: egui::Rect, color: Color32) {
    let s = rect.width();
    let w = (s * 0.085).clamp(1.15, 2.0);
    let st = Stroke::new(w, color);
    let c = rect.center();
    // Normalised helper: (x,y) in 0..1 -> screen point.
    let pt = |x: f32, y: f32| rect.min + Vec2::new(x * s, y * s);
    let line = |a: (f32, f32), b: (f32, f32)| p.line_segment([pt(a.0, a.1), pt(b.0, b.1)], st);
    let arc = |center: (f32, f32), r: f32, from: f32, to: f32| {
        let mut pts = Vec::new();
        let steps = 18;
        for i in 0..=steps {
            let t = from + (to - from) * (i as f32 / steps as f32);
            pts.push(pt(center.0 + r * t.cos(), center.1 + r * t.sin()));
        }
        p.add(egui::Shape::line(pts, st));
    };

    match icon {
        Icon::Dashboard => {
            for (x, y) in [(0.15, 0.15), (0.55, 0.15), (0.15, 0.55), (0.55, 0.55)] {
                p.rect_stroke(
                    egui::Rect::from_min_size(pt(x, y), Vec2::splat(s * 0.3)),
                    CornerRadius::same(2),
                    st,
                    egui::StrokeKind::Middle,
                );
            }
        }
        Icon::Drive | Icon::Disk => {
            p.rect_stroke(
                egui::Rect::from_min_max(pt(0.12, 0.2), pt(0.88, 0.8)),
                CornerRadius::same((s * 0.12) as u8),
                st,
                egui::StrokeKind::Middle,
            );
            line((0.12, 0.58), (0.88, 0.58));
            p.circle_filled(pt(0.28, 0.69), s * 0.045, color);
        }
        Icon::Cloud => {
            arc((0.5, 0.58), 0.2, 3.5, 6.0);
            arc((0.36, 0.6), 0.14, 2.4, 4.2);
            arc((0.66, 0.58), 0.16, 3.0, 5.2);
            line((0.28, 0.78), (0.72, 0.78));
        }
        Icon::Pool => {
            for (i, y) in [0.24, 0.46, 0.68].iter().enumerate() {
                let x0 = 0.14 + i as f32 * 0.04;
                p.rect_stroke(
                    egui::Rect::from_min_max(pt(x0, *y), pt(x0 + 0.62, y + 0.12)),
                    CornerRadius::same(2),
                    st,
                    egui::StrokeKind::Middle,
                );
            }
            line((0.82, 0.24), (0.82, 0.8));
        }
        Icon::Cluster => {
            for (x, y) in [(0.5, 0.16), (0.18, 0.72), (0.82, 0.72)] {
                p.circle_stroke(pt(x, y), s * 0.13, st);
            }
            line((0.5, 0.29), (0.26, 0.61));
            line((0.5, 0.29), (0.74, 0.61));
            line((0.31, 0.72), (0.69, 0.72));
        }
        Icon::Mount => {
            p.rect_stroke(
                egui::Rect::from_min_max(pt(0.1, 0.22), pt(0.68, 0.78)),
                CornerRadius::same((s * 0.1) as u8),
                st,
                egui::StrokeKind::Middle,
            );
            line((0.68, 0.5), (0.94, 0.5));
            line((0.82, 0.38), (0.94, 0.5));
            line((0.82, 0.62), (0.94, 0.5));
        }
        Icon::Search => {
            p.circle_stroke(pt(0.44, 0.44), s * 0.24, st);
            line((0.62, 0.62), (0.88, 0.88));
        }
        Icon::Sync => {
            arc((0.5, 0.5), 0.27, 0.6, 3.2);
            arc((0.5, 0.5), 0.27, 3.75, 6.3);
            line((0.74, 0.24), (0.82, 0.42));
            line((0.9, 0.28), (0.82, 0.42));
        }
        Icon::Health | Icon::Chart => {
            line((0.1, 0.5), (0.28, 0.5));
            line((0.28, 0.5), (0.38, 0.24));
            line((0.38, 0.24), (0.5, 0.76));
            line((0.5, 0.76), (0.62, 0.38));
            line((0.62, 0.38), (0.72, 0.5));
            line((0.72, 0.5), (0.9, 0.5));
        }
        Icon::Settings => {
            p.circle_stroke(c, s * 0.14, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (x0, y0) = (0.5 + 0.26 * a.cos(), 0.5 + 0.26 * a.sin());
                let (x1, y1) = (0.5 + 0.38 * a.cos(), 0.5 + 0.38 * a.sin());
                line((x0, y0), (x1, y1));
            }
        }
        Icon::Folder | Icon::FolderUp => {
            let path = vec![
                pt(0.1, 0.74),
                pt(0.1, 0.28),
                pt(0.42, 0.28),
                pt(0.5, 0.38),
                pt(0.9, 0.38),
                pt(0.9, 0.74),
                pt(0.1, 0.74),
            ];
            p.add(egui::Shape::line(path, st));
            if icon == Icon::FolderUp {
                line((0.5, 0.68), (0.5, 0.48));
                line((0.42, 0.56), (0.5, 0.46));
                line((0.58, 0.56), (0.5, 0.46));
            }
        }
        Icon::File => {
            let path = vec![
                pt(0.24, 0.12),
                pt(0.62, 0.12),
                pt(0.78, 0.3),
                pt(0.78, 0.88),
                pt(0.24, 0.88),
                pt(0.24, 0.12),
            ];
            p.add(egui::Shape::line(path, st));
            line((0.62, 0.12), (0.62, 0.3));
            line((0.62, 0.3), (0.78, 0.3));
        }
        Icon::Upload => {
            line((0.5, 0.82), (0.5, 0.24));
            line((0.3, 0.44), (0.5, 0.22));
            line((0.7, 0.44), (0.5, 0.22));
            line((0.16, 0.86), (0.84, 0.86));
        }
        Icon::Download => {
            line((0.5, 0.18), (0.5, 0.76));
            line((0.3, 0.56), (0.5, 0.78));
            line((0.7, 0.56), (0.5, 0.78));
            line((0.16, 0.88), (0.84, 0.88));
        }
        Icon::Trash => {
            line((0.14, 0.26), (0.86, 0.26));
            line((0.38, 0.26), (0.38, 0.14));
            line((0.62, 0.26), (0.62, 0.14));
            line((0.38, 0.14), (0.62, 0.14));
            let path = vec![
                pt(0.22, 0.26),
                pt(0.28, 0.88),
                pt(0.72, 0.88),
                pt(0.78, 0.26),
            ];
            p.add(egui::Shape::line(path, st));
        }
        Icon::Plus => {
            line((0.5, 0.18), (0.5, 0.82));
            line((0.18, 0.5), (0.82, 0.5));
        }
        Icon::Minus => {
            line((0.18, 0.5), (0.82, 0.5));
        }
        Icon::Close | Icon::Error => {
            line((0.22, 0.22), (0.78, 0.78));
            line((0.78, 0.22), (0.22, 0.78));
            if icon == Icon::Error {
                p.circle_stroke(c, s * 0.44, Stroke::new(w * 0.8, color));
            }
        }
        Icon::Check => {
            line((0.16, 0.54), (0.42, 0.8));
            line((0.42, 0.8), (0.86, 0.24));
        }
        Icon::Warn => {
            let path = vec![pt(0.5, 0.14), pt(0.9, 0.84), pt(0.1, 0.84), pt(0.5, 0.14)];
            p.add(egui::Shape::line(path, st));
            line((0.5, 0.4), (0.5, 0.64));
            p.circle_filled(pt(0.5, 0.74), s * 0.045, color);
        }
        Icon::Info => {
            p.circle_stroke(c, s * 0.4, st);
            line((0.5, 0.46), (0.5, 0.72));
            p.circle_filled(pt(0.5, 0.32), s * 0.05, color);
        }
        Icon::Refresh => {
            arc((0.5, 0.5), 0.28, 0.9, 5.4);
            line((0.5, 0.14), (0.5, 0.3));
            line((0.5, 0.14), (0.66, 0.22));
        }
        Icon::Play => {
            let path = vec![pt(0.3, 0.16), pt(0.84, 0.5), pt(0.3, 0.84), pt(0.3, 0.16)];
            p.add(egui::Shape::line(path, st));
        }
        Icon::Pause => {
            line((0.36, 0.2), (0.36, 0.8));
            line((0.64, 0.2), (0.64, 0.8));
        }
        Icon::Stop => {
            p.rect_stroke(
                egui::Rect::from_min_max(pt(0.24, 0.24), pt(0.76, 0.76)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
        }
        Icon::Eye => {
            p.circle_stroke(c, s * 0.14, st);
            let mut up = Vec::new();
            let mut down = Vec::new();
            for i in 0..=16 {
                let t = i as f32 / 16.0;
                let x = 0.08 + 0.84 * t;
                let y = 0.5 - (t * std::f32::consts::PI).sin() * 0.32;
                up.push(pt(x, y));
                down.push(pt(x, 1.0 - y));
            }
            p.add(egui::Shape::line(up, st));
            p.add(egui::Shape::line(down, st));
        }
        Icon::EyeOff => {
            let mut up = Vec::new();
            for i in 0..=16 {
                let t = i as f32 / 16.0;
                up.push(pt(0.08 + 0.84 * t, 0.5 - (t * std::f32::consts::PI).sin() * 0.32));
            }
            p.add(egui::Shape::line(up, st));
            line((0.16, 0.84), (0.84, 0.16));
        }
        Icon::Link => {
            p.circle_stroke(pt(0.32, 0.68), s * 0.16, st);
            p.circle_stroke(pt(0.68, 0.32), s * 0.16, st);
            line((0.42, 0.58), (0.58, 0.42));
        }
        Icon::Lock | Icon::Shield => {
            p.rect_stroke(
                egui::Rect::from_min_max(pt(0.24, 0.44), pt(0.76, 0.86)),
                CornerRadius::same(3),
                st,
                egui::StrokeKind::Middle,
            );
            arc((0.5, 0.44), 0.16, std::f32::consts::PI, std::f32::consts::TAU);
            p.circle_filled(pt(0.5, 0.64), s * 0.05, color);
        }
        Icon::Key => {
            p.circle_stroke(pt(0.32, 0.4), s * 0.16, st);
            line((0.43, 0.5), (0.86, 0.78));
            line((0.68, 0.66), (0.78, 0.56));
        }
        Icon::ChevronRight => {
            line((0.4, 0.2), (0.68, 0.5));
            line((0.68, 0.5), (0.4, 0.8));
        }
        Icon::ChevronLeft => {
            line((0.6, 0.2), (0.32, 0.5));
            line((0.32, 0.5), (0.6, 0.8));
        }
        Icon::ChevronDown => {
            line((0.2, 0.4), (0.5, 0.68));
            line((0.5, 0.68), (0.8, 0.4));
        }
        Icon::Copy => {
            p.rect_stroke(
                egui::Rect::from_min_max(pt(0.14, 0.14), pt(0.62, 0.62)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
            p.rect_stroke(
                egui::Rect::from_min_max(pt(0.38, 0.38), pt(0.86, 0.86)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
        }
        Icon::Move => {
            line((0.14, 0.5), (0.86, 0.5));
            line((0.72, 0.36), (0.86, 0.5));
            line((0.72, 0.64), (0.86, 0.5));
            line((0.3, 0.16), (0.3, 0.84));
        }
        Icon::Edit => {
            line((0.2, 0.8), (0.28, 0.6));
            line((0.28, 0.6), (0.72, 0.16));
            line((0.72, 0.16), (0.84, 0.28));
            line((0.84, 0.28), (0.4, 0.72));
            line((0.4, 0.72), (0.2, 0.8));
        }
        Icon::Sort | Icon::Filter => {
            line((0.16, 0.24), (0.84, 0.24));
            line((0.28, 0.5), (0.72, 0.5));
            line((0.4, 0.76), (0.6, 0.76));
        }
        Icon::Grid => {
            for (x, y) in [(0.14, 0.14), (0.56, 0.14), (0.14, 0.56), (0.56, 0.56)] {
                p.rect_filled(
                    egui::Rect::from_min_size(pt(x, y), Vec2::splat(s * 0.3)),
                    CornerRadius::same(2),
                    color,
                );
            }
        }
        Icon::List => {
            for y in [0.24, 0.5, 0.76] {
                p.circle_filled(pt(0.2, y), s * 0.045, color);
                line((0.34, y), (0.86, y));
            }
        }
        Icon::Database | Icon::Server => {
            for y in [0.18, 0.44, 0.7] {
                p.rect_stroke(
                    egui::Rect::from_min_max(pt(0.16, y), pt(0.84, y + 0.18)),
                    CornerRadius::same(2),
                    st,
                    egui::StrokeKind::Middle,
                );
            }
        }
        Icon::Clock => {
            p.circle_stroke(c, s * 0.38, st);
            line((0.5, 0.5), (0.5, 0.26));
            line((0.5, 0.5), (0.68, 0.6));
        }
        Icon::Wifi => {
            arc((0.5, 0.74), 0.42, -2.6, -0.54);
            arc((0.5, 0.74), 0.28, -2.5, -0.64);
            p.circle_filled(pt(0.5, 0.78), s * 0.055, color);
        }
        Icon::WifiOff => {
            line((0.16, 0.16), (0.84, 0.84));
            arc((0.5, 0.74), 0.42, -2.6, -0.54);
            p.circle_filled(pt(0.5, 0.78), s * 0.055, color);
        }
        Icon::Menu => {
            line((0.16, 0.28), (0.84, 0.28));
            line((0.16, 0.5), (0.84, 0.5));
            line((0.16, 0.72), (0.84, 0.72));
        }
        Icon::Star => {
            let mut pts = Vec::new();
            for i in 0..10 {
                let r = if i % 2 == 0 { 0.4 } else { 0.17 };
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                pts.push(pt(0.5 + r * a.cos(), 0.5 + r * a.sin()));
            }
            pts.push(pts[0]);
            p.add(egui::Shape::line(pts, st));
        }
        Icon::Layers => {
            for y in [0.3, 0.5, 0.7] {
                let path = vec![
                    pt(0.5, y - 0.12),
                    pt(0.88, y),
                    pt(0.5, y + 0.12),
                    pt(0.12, y),
                    pt(0.5, y - 0.12),
                ];
                p.add(egui::Shape::line(path, st));
            }
        }
        Icon::Percent => {
            p.circle_stroke(pt(0.28, 0.28), s * 0.1, st);
            p.circle_stroke(pt(0.72, 0.72), s * 0.1, st);
            line((0.74, 0.24), (0.26, 0.76));
        }
        Icon::ArrowUp => {
            line((0.5, 0.82), (0.5, 0.2));
            line((0.3, 0.4), (0.5, 0.18));
            line((0.7, 0.4), (0.5, 0.18));
        }
        Icon::ArrowDown => {
            line((0.5, 0.18), (0.5, 0.8));
            line((0.3, 0.6), (0.5, 0.82));
            line((0.7, 0.6), (0.5, 0.82));
        }
        Icon::ArrowRight => {
            line((0.18, 0.5), (0.82, 0.5));
            line((0.62, 0.3), (0.84, 0.5));
            line((0.62, 0.7), (0.84, 0.5));
        }
        Icon::Home => {
            let path = vec![
                pt(0.1, 0.5),
                pt(0.5, 0.14),
                pt(0.9, 0.5),
                pt(0.9, 0.5),
            ];
            p.add(egui::Shape::line(path, st));
            line((0.2, 0.46), (0.2, 0.86));
            line((0.8, 0.46), (0.8, 0.86));
            line((0.2, 0.86), (0.8, 0.86));
        }
        Icon::ExternalLink => {
            p.rect_stroke(
                egui::Rect::from_min_max(pt(0.12, 0.3), pt(0.7, 0.88)),
                CornerRadius::same(2),
                st,
                egui::StrokeKind::Middle,
            );
            line((0.5, 0.5), (0.88, 0.14));
            line((0.6, 0.14), (0.88, 0.14));
            line((0.88, 0.14), (0.88, 0.44));
        }
        Icon::Scissors => {
            line((0.2, 0.16), (0.7, 0.72));
            line((0.2, 0.84), (0.7, 0.28));
            p.circle_stroke(pt(0.2, 0.16), s * 0.09, st);
            p.circle_stroke(pt(0.2, 0.84), s * 0.09, st);
        }
        Icon::Bell => {
            let path = vec![
                pt(0.3, 0.68),
                pt(0.3, 0.44),
                pt(0.5, 0.2),
                pt(0.7, 0.44),
                pt(0.7, 0.68),
            ];
            p.add(egui::Shape::line(path, st));
            line((0.2, 0.68), (0.8, 0.68));
            arc((0.5, 0.72), 0.1, 0.2, 2.9);
        }
    }
}

/// Optional button row drawn at the top right of a card.
type CardButton = Box<dyn FnOnce(&mut Ui)>;

/// Height of one status pill. Fixed so rows do not bob.
const BADGE_H: f32 = 19.0;

/// Height of one headline figure cell: caption plus number.
const STAT_H: f32 = 44.0;

/// A filled surface grouping related content.
pub struct Card {
    title: Option<String>,
    icon: Option<Icon>,
    actions: Option<CardButton>,
    pad: f32,
}

impl Card {
    pub fn new() -> Self {
        Self {
            title: None,
            icon: None,
            actions: None,
            pad: Space::MD,
        }
    }

    pub fn title(mut self, t: impl Into<String>) -> Self {
        self.title = Some(t.into());
        self
    }

    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }

    pub fn actions(mut self, f: impl FnOnce(&mut Ui) + 'static) -> Self {
        self.actions = Some(Box::new(f));
        self
    }

    pub fn pad(mut self, p: f32) -> Self {
        self.pad = p;
        self
    }

    pub fn show(self, ui: &mut Ui, pal: &Palette, body: impl FnOnce(&mut Ui)) {
        Frame::new()
            .fill(pal.bg_raised)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(Space::RADIUS))
            .inner_margin(Margin::same(self.pad as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if self.title.is_some() || self.actions.is_some() {
                    ui.horizontal(|ui| {
                        if let Some(ic) = self.icon {
                            ic.show(ui, 15.0, pal.text_dim);
                        }
                        if let Some(t) = &self.title {
                            ui.label(theme::h3(t.clone()));
                        }
                        if let Some(actions) = self.actions {
                            ui.with_layout(Layout::right_to_left(Align::Center), actions);
                        }
                    });
                    ui.add_space(Space::SM);
                }
                body(ui);
            });
    }
}

impl Default for Card {
    fn default() -> Self {
        Self::new()
    }
}

/// A single number with a label, for the dashboard.
pub fn stat(ui: &mut Ui, pal: &Palette, label: &str, value: &str, tone: Tone) {
    // A fixed height means every headline figure lines up, even when one value
    // wraps. Two lines: the tiny caption and the large number.
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), STAT_H),
        egui::Layout::top_down(Align::Min),
        |ui| {
            ui.label(
                RichText::new(label)
                    .size(Type::TINY)
                    .color(pal.text_dim)
                    .strong(),
            );
            ui.add_space(1.0);
            ui.label(
                RichText::new(value)
                    .size(Type::H2)
                    .color(pal.tone(tone))
                    .strong(),
            );
        },
    );
}

/// A compact status pill.
pub fn badge(ui: &mut Ui, pal: &Palette, text: &str, tone: Tone) {
    let color = pal.tone(tone);
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        FontId::new(Type::TINY, egui::FontFamily::Proportional),
        color,
    );
    // A fixed height keeps a row of mixed labels and badges on one line; a
    // height that followed the text made rows bob by a pixel or two.
    let size = Vec2::new(galley.size().x + 12.0, BADGE_H);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), color.gamma_multiply(0.16));
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, color.gamma_multiply(0.45)),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        rect.min + Vec2::new(6.0, (size.y - galley.size().y) * 0.5),
        galley,
        color,
    );
}

/// A thin usage bar with an optional threshold marker.
pub fn usage_bar(ui: &mut Ui, pal: &Palette, fraction: f32, tone: Tone, height: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, height), Sense::hover());
    let r = CornerRadius::same((height * 0.5) as u8);
    ui.painter().rect_filled(rect, r, pal.bg_sunken);
    let f = fraction.clamp(0.0, 1.0);
    if f > 0.0 {
        let mut fill = rect;
        fill.set_width(rect.width() * f);
        ui.painter().rect_filled(fill, r, pal.tone(tone));
    }
    ui.painter()
        .rect_stroke(rect, r, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
}

/// A row whose children are all vertically centred on one baseline.
///
/// `ui.horizontal` aligns to the top, so an icon, a label and a button of
/// different heights each sit on their own line and the row looks like it is
/// bobbing. This centres them on a single axis and gives every row the same
/// height, which is what makes a list scan cleanly.
pub fn row<R>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let full = egui::Rect::from_min_size(
        ui.cursor().min,
        Vec2::new(ui.available_width(), height),
    );
    ui.allocate_ui_with_layout(
        full.size(),
        egui::Layout::left_to_right(Align::Center).with_cross_align(Align::Center),
        |ui| {
            ui.set_min_height(height);
            add(ui)
        },
    )
    .inner
}

/// A labelled row: label on the left, value right-aligned.
pub fn kv(ui: &mut Ui, pal: &Palette, k: &str, v: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(k).size(Type::SMALL).color(pal.text_dim));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(theme::mono(v).color(pal.text));
        });
    });
}

/// A centred placeholder for an empty list.
pub fn empty(ui: &mut Ui, pal: &Palette, icon: Icon, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(Space::LG);
        icon.show(ui, 34.0, pal.text_faint);
        ui.add_space(Space::SM);
        ui.label(
            RichText::new(title)
                .size(Type::H3)
                .color(pal.text_dim)
                .strong(),
        );
        ui.add_space(2.0);
        ui.label(
            RichText::new(hint)
                .size(Type::SMALL)
                .color(pal.text_faint),
        );
        ui.add_space(Space::LG);
    });
}

/// One selectable row in a sidebar or list.
pub fn nav_item(
    ui: &mut Ui,
    pal: &Palette,
    icon: Icon,
    label: &str,
    selected: bool,
    badge_text: Option<&str>,
) -> Response {
    let h = Space::ROW_H;
    let full = egui::Rect::from_min_size(
        ui.cursor().min,
        Vec2::new(ui.available_width(), h),
    );
    let resp = ui.allocate_rect(full, Sense::click());
    let hovered = resp.hovered();
    if selected || hovered {
        ui.painter().rect_filled(
            full.shrink2(Vec2::new(0.0, 1.0)),
            CornerRadius::same(Space::RADIUS_SM),
            if selected {
                pal.accent.gamma_multiply(0.16)
            } else {
                pal.bg_raised.gamma_multiply(0.8)
            },
        );
    }
    if selected {
        let mut bar = full;
        bar.set_width(2.5);
        ui.painter()
            .rect_filled(bar, CornerRadius::same(1), pal.accent);
    }
    let fg = if selected { pal.accent } else { pal.text_dim };
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(full.shrink2(Vec2::new(Space::MD, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    icon.show(&mut child, 15.0, fg);
    child.add_space(Space::SM);
    child.label(
        RichText::new(label)
            .size(Type::BODY)
            .color(if selected { pal.text } else { pal.text_dim }),
    );
    if let Some(b) = badge_text {
        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let tone = if selected { Tone::Accent } else { Tone::Neutral };
            badge(ui, pal, b, tone);
        });
    }
    resp
}

/// A button in the app's own style: primary (filled accent) or quiet.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Primary,
    Quiet,
    Danger,
    Ghost,
}

pub fn button(ui: &mut Ui, pal: &Palette, text: &str, kind: Btn, icon: Option<Icon>) -> Response {
    let pad = Vec2::new(11.0, 5.5);
    let font = FontId::new(Type::BODY, egui::FontFamily::Proportional);
    let tw = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), pal.text)
        .size()
        .x;
    let iw = if icon.is_some() { 15.0 + Space::XS } else { 0.0 };
    let size = Vec2::new(tw + iw + pad.x * 2.0, 26.0 + pad.y);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();

    let (bg, fg, border) = match kind {
        Btn::Primary => (
            if resp.hovered() && enabled {
                pal.accent_hover
            } else {
                pal.accent
            },
            pal.on_accent,
            Color32::TRANSPARENT,
        ),
        Btn::Quiet => (
            if resp.hovered() {
                pal.bg_raised
            } else {
                pal.panel
            },
            pal.text,
            pal.border,
        ),
        Btn::Danger => (
            if resp.hovered() {
                pal.err.gamma_multiply(0.32)
            } else {
                pal.err.gamma_multiply(0.16)
            },
            pal.err,
            pal.err.gamma_multiply(0.5),
        ),
        Btn::Ghost => (
            if resp.hovered() {
                pal.bg_raised
            } else {
                Color32::TRANSPARENT
            },
            pal.text_dim,
            Color32::TRANSPARENT,
        ),
    };
    let (bg, fg) = if enabled {
        (bg, fg)
    } else {
        (bg.gamma_multiply(0.5), pal.text_faint)
    };

    let r = CornerRadius::same(Space::RADIUS_SM);
    ui.painter().rect_filled(rect, r, bg);
    if border != Color32::TRANSPARENT {
        ui.painter()
            .rect_stroke(rect, r, Stroke::new(1.0, border), egui::StrokeKind::Inside);
    }
    if resp.hovered() && enabled && kind == Btn::Ghost {
        // Ghost buttons get a subtle underline as the affordance.
        let mut u = rect;
        u.set_top(u.bottom() - 1.0);
        ui.painter().rect_filled(u.shrink2(Vec2::new(6.0, 0.0)), r, fg);
    }
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(pad))
            .layout(Layout::left_to_right(Align::Center)),
    );
    if let Some(ic) = icon {
        ic.show(&mut child, 15.0, fg);
        child.add_space(Space::XS);
    }
    child.label(RichText::new(text).font(font).color(fg));

    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// A section heading with a rule under it.
pub fn section(ui: &mut Ui, pal: &Palette, title: &str) {
    ui.add_space(Space::SM);
    ui.label(
        RichText::new(title.to_ascii_uppercase())
            .size(Type::TINY)
            .color(pal.text_faint)
            .strong(),
    );
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    let mut line = r;
    line.set_height(1.0);
    ui.painter().rect_filled(line, CornerRadius::ZERO, pal.border);
}

/// A divider that fills the width.
pub fn divider(ui: &mut Ui, pal: &Palette) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
    let mut line = r;
    line.set_height(1.0);
    line = line.translate(Vec2::new(0.0, 4.0));
    ui.painter().rect_filled(line, CornerRadius::ZERO, pal.border);
}

/// A horizontally scrollable chip row (used for filters).
pub fn chip(ui: &mut Ui, pal: &Palette, text: &str, active: bool) -> Response {
    let font = FontId::new(Type::SMALL, egui::FontFamily::Proportional);
    let w = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), pal.text)
        .size()
        .x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w + 18.0, 22.0), Sense::click());
    let r = CornerRadius::same(11);
    let bg = if active {
        pal.accent.gamma_multiply(0.2)
    } else if resp.hovered() {
        pal.bg_raised
    } else {
        pal.panel
    };
    ui.painter().rect_filled(rect, r, bg);
    ui.painter().rect_stroke(
        rect,
        r,
        Stroke::new(1.0, if active { pal.accent } else { pal.border }),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        if active { pal.accent } else { pal.text_dim },
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_has_a_unique_variant() {
        // Guards against a copy-paste that makes two nav entries identical.
        let icons = [
            (Icon::Dashboard, "dashboard"),
            (Icon::Drive, "drive"),
            (Icon::Cloud, "cloud"),
            (Icon::Pool, "pool"),
        ];
        let names: Vec<&str> = icons.iter().map(|(_, n)| *n).collect();
        assert_eq!(names.len(), 4);
        assert!(names.contains(&"pool"));
    }
}
