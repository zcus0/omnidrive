//! The design system: one place that defines spacing, type, colour and the
//! widget vocabulary every page uses, so the whole app looks like one product.

use egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, RichText, Stroke, TextStyle,
    ThemePreference, Vec2, Visuals,
};

/// Every colour the app uses. Two palettes, identical roles.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub bg_raised: Color32,
    pub bg_sunken: Color32,
    pub panel: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub text_faint: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_dim: Color32,
    pub on_accent: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    pub info: Color32,
    pub selection: Color32,
    pub shadow: Color32,
}

impl Palette {
    pub fn dark(accent: Color32) -> Self {
        Self {
            bg: Color32::from_rgb(0x0e, 0x10, 0x16),
            bg_raised: Color32::from_rgb(0x16, 0x1a, 0x23),
            bg_sunken: Color32::from_rgb(0x0a, 0x0c, 0x11),
            panel: Color32::from_rgb(0x12, 0x16, 0x1e),
            border: Color32::from_rgb(0x24, 0x2a, 0x36),
            border_strong: Color32::from_rgb(0x34, 0x3d, 0x4d),
            text: Color32::from_rgb(0xe8, 0xec, 0xf4),
            text_dim: Color32::from_rgb(0x9a, 0xa4, 0xb6),
            text_faint: Color32::from_rgb(0x62, 0x6c, 0x7c),
            accent,
            accent_hover: lighten(accent, 0.16),
            accent_dim: darken(accent, 0.45),
            on_accent: Color32::from_rgb(0x08, 0x0a, 0x0f),
            ok: Color32::from_rgb(0x3f, 0xc9, 0x7a),
            warn: Color32::from_rgb(0xe8, 0xb3, 0x39),
            err: Color32::from_rgb(0xef, 0x5a, 0x5a),
            info: Color32::from_rgb(0x51, 0xae, 0xf5),
            selection: Color32::from_rgba_premultiplied(0x5b, 0x8c, 0xff, 0x30),
            shadow: Color32::from_black_alpha(140),
        }
    }

    pub fn light(accent: Color32) -> Self {
        Self {
            bg: Color32::from_rgb(0xf5, 0xf7, 0xfb),
            bg_raised: Color32::WHITE,
            bg_sunken: Color32::from_rgb(0xe9, 0xed, 0xf4),
            panel: Color32::from_rgb(0xff, 0xff, 0xff),
            border: Color32::from_rgb(0xd8, 0xdf, 0xea),
            border_strong: Color32::from_rgb(0xbc, 0xc6, 0xd6),
            text: Color32::from_rgb(0x14, 0x1a, 0x24),
            text_dim: Color32::from_rgb(0x5a, 0x65, 0x76),
            text_faint: Color32::from_rgb(0x8b, 0x96, 0xa8),
            accent,
            accent_hover: darken(accent, 0.12),
            accent_dim: lighten(accent, 0.55),
            on_accent: Color32::WHITE,
            ok: Color32::from_rgb(0x18, 0x9a, 0x52),
            warn: Color32::from_rgb(0xb5, 0x78, 0x00),
            err: Color32::from_rgb(0xd1, 0x3b, 0x3b),
            info: Color32::from_rgb(0x1a, 0x73, 0xc2),
            selection: Color32::from_rgba_premultiplied(0x5b, 0x8c, 0xff, 0x28),
            shadow: Color32::from_black_alpha(36),
        }
    }

    /// Colour for a status tone.
    pub fn tone(&self, tone: Tone) -> Color32 {
        match tone {
            Tone::Neutral => self.text_dim,
            Tone::Ok => self.ok,
            Tone::Warn => self.warn,
            Tone::Err => self.err,
            Tone::Info => self.info,
            Tone::Accent => self.accent,
        }
    }
}

pub fn lighten(c: Color32, amt: f32) -> Color32 {
    let [r, g, b, a] = c.to_array();
    let f = |x: u8| ((x as f32) + (255.0 - x as f32) * amt).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(f(r), f(g), f(b), a)
}

pub fn darken(c: Color32, amt: f32) -> Color32 {
    let [r, g, b, a] = c.to_array();
    let f = |x: u8| ((x as f32) * (1.0 - amt)).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(f(r), f(g), f(b), a)
}

/// Parse "#rrggbb" with a fallback.
pub fn parse_hex(s: &str, fallback: Color32) -> Color32 {
    let t = s.trim().trim_start_matches('#');
    if t.len() != 6 {
        return fallback;
    }
    let v = u32::from_str_radix(t, 16).ok();
    match v {
        Some(v) => Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8),
        None => fallback,
    }
}

pub fn to_hex(c: Color32) -> String {
    let [r, g, b, _] = c.to_array();
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Ok,
    Warn,
    Err,
    Info,
    Accent,
}

/// Spacing scale, in points at 1.0 scale.
pub struct Space;
impl Space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 18.0;
    pub const XL: f32 = 28.0;
    pub const RADIUS: u8 = 8;
    pub const RADIUS_SM: u8 = 5;
    pub const ROW_H: f32 = 30.0;
    pub const SIDEBAR_W: f32 = 212.0;
    pub const TOPBAR_H: f32 = 52.0;
}

/// Type scale. Sizes are base sizes; the app multiplies by the user's UI scale.
pub struct Type;
impl Type {
    pub const BODY: f32 = 13.5;
    pub const SMALL: f32 = 12.0;
    pub const TINY: f32 = 11.0;
    pub const H1: f32 = 21.0;
    pub const H2: f32 = 16.5;
    pub const H3: f32 = 14.5;
    pub const MONO: f32 = 12.5;
}

/// Build the egui style for one theme, from our palette.
pub fn style_for(p: &Palette, density: u8, scale: f32) -> egui::Style {
    let mut style = egui::Style::default();

    let row = match density {
        0 => Space::ROW_H - 4.0,
        2 => Space::ROW_H + 6.0,
        _ => Space::ROW_H,
    };
    let gap = match density {
        0 => Space::XS as f32,
        2 => Space::MD as f32,
        _ => Space::SM as f32,
    };

    style.spacing.item_spacing = Vec2::new(gap, gap * 0.75);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.interact_size.y = row;
    style.spacing.window_margin = egui::Margin::same(12);
    style.spacing.menu_margin = egui::Margin::same(8);
    style.spacing.indent = 16.0;
    style.spacing.slider_width = 160.0;
    style.spacing.combo_width = 160.0;
    style.animation_time = 0.10;

    let mut text = std::collections::BTreeMap::new();
    text.insert(
        TextStyle::Heading,
        FontId::new(Type::H1 * scale, FontFamily::Proportional),
    );
    text.insert(
        TextStyle::Body,
        FontId::new(Type::BODY * scale, FontFamily::Proportional),
    );
    text.insert(
        TextStyle::Button,
        FontId::new(Type::BODY * scale, FontFamily::Proportional),
    );
    text.insert(
        TextStyle::Small,
        FontId::new(Type::SMALL * scale, FontFamily::Proportional),
    );
    text.insert(
        TextStyle::Monospace,
        FontId::new(Type::MONO * scale, FontFamily::Monospace),
    );
    style.text_styles = text;

    let mut v = if p.bg.r() > 128 {
        Visuals::light()
    } else {
        Visuals::dark()
    };
    v.panel_fill = p.panel;
    v.window_fill = p.bg_raised;
    v.extreme_bg_color = p.bg_sunken;
    v.faint_bg_color = p.bg_raised;
    v.override_text_color = Some(p.text);
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: p.shadow,
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: p.shadow,
    };
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.err;

    let w = &mut v.widgets;
    for s in [
        &mut w.noninteractive,
        &mut w.inactive,
        &mut w.hovered,
        &mut w.active,
        &mut w.open,
    ] {
        s.corner_radius = CornerRadius::same(Space::RADIUS_SM);
        s.fg_stroke = Stroke::new(1.0, p.text);
    }
    w.noninteractive.bg_fill = p.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.weak_bg_fill = p.panel;

    w.inactive.bg_fill = p.bg_raised;
    w.inactive.weak_bg_fill = p.bg_raised;
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.inactive.fg_stroke = Stroke::new(1.0, p.text);

    w.hovered.bg_fill = lighten(p.bg_raised, 0.06);
    w.hovered.weak_bg_fill = lighten(p.bg_raised, 0.06);
    w.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    w.hovered.fg_stroke = Stroke::new(1.0, p.text);

    w.active.bg_fill = p.accent_dim;
    w.active.weak_bg_fill = p.accent_dim;
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    w.active.fg_stroke = Stroke::new(1.0, p.text);

    w.open.bg_fill = p.bg_raised;
    w.open.bg_stroke = Stroke::new(1.0, p.border_strong);

    style.visuals = v;
    style
}

/// Apply the whole theme to a context.
pub fn apply(ctx: &Context, palette: &Palette, theme: ThemePreference, density: u8, scale: f32) {
    ctx.set_theme(theme);
    ctx.all_styles_mut(|s| {
        *s = style_for(palette, density, scale);
    });
    ctx.set_zoom_factor(scale);
}

/// A heading inside a page.
pub fn h1(text: impl Into<String>) -> RichText {
    RichText::new(text).size(Type::H1).strong()
}

pub fn h2(text: impl Into<String>) -> RichText {
    RichText::new(text).size(Type::H2).strong()
}

pub fn h3(text: impl Into<String>) -> RichText {
    RichText::new(text).size(Type::H3).strong()
}

pub fn dim(text: impl Into<String>) -> RichText {
    RichText::new(text).size(Type::BODY)
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(Type::SMALL)
}

pub fn mono(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .size(Type::MONO)
        .family(FontFamily::Monospace)
}

/// Colour for a file extension, used by the explorer and analyzer.
pub fn ext_color(p: &Palette, ext: &str) -> Color32 {
    match ext.to_ascii_lowercase().as_str() {
        "mkv" | "mp4" | "avi" | "mov" | "webm" | "m4v" | "wmv" | "flv" => {
            Color32::from_rgb(0xc0, 0x7a, 0xf0)
        }
        "mp3" | "flac" | "wav" | "aac" | "ogg" | "m4a" | "opus" => {
            Color32::from_rgb(0x6d, 0xd0, 0xc8)
        }
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "raw" | "bmp" | "svg" => {
            Color32::from_rgb(0xf0, 0xa5, 0x5a)
        }
        "pdf" | "doc" | "docx" | "txt" | "md" | "odt" | "rtf" | "xls" | "xlsx" | "csv"
        | "ppt" | "pptx" => Color32::from_rgb(0x6a, 0xa8, 0xf5),
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" => {
            Color32::from_rgb(0xd8, 0x9a, 0x6a)
        }
        "rs" | "ts" | "tsx" | "js" | "py" | "go" | "c" | "h" | "cpp" | "java" | "sh" | "toml"
        | "json" | "yaml" | "yml" => Color32::from_rgb(0x8f, 0xd0, 0x6a),
        "exe" | "msi" | "dmg" | "appimage" | "deb" | "rpm" | "apk" | "iso" => {
            Color32::from_rgb(0xb0, 0xb8, 0xc8)
        }
        _ => p.text_dim,
    }
}

/// Colour for a backend kind, used by icons and chips.
pub fn kind_color(p: &Palette, k: omni_vfs::BackendKind) -> Color32 {
    use omni_vfs::BackendKind as K;
    match k {
        K::Local => p.info,
        K::GoogleDrive => Color32::from_rgb(0x4a, 0x9d, 0xf0),
        K::OneDrive => Color32::from_rgb(0x2e, 0x8c, 0xe0),
        K::Dropbox => Color32::from_rgb(0x3d, 0x7d, 0xf0),
        K::Box => Color32::from_rgb(0x2f, 0x7c, 0xd0),
        K::Mega => Color32::from_rgb(0xd8, 0x3a, 0x3a),
        K::Pcloud => Color32::from_rgb(0x2f, 0xa8, 0x8c),
        K::Yandex => Color32::from_rgb(0xd0, 0x3a, 0x3a),
        K::Icloud => Color32::from_rgb(0x5f, 0xa8, 0xe8),
        K::S3 => Color32::from_rgb(0xe8, 0x8a, 0x3c),
        K::WebDav => Color32::from_rgb(0x9a, 0x7a, 0xe0),
        K::Sftp | K::Ftp | K::Smb | K::Nextcloud | K::Synology => {
            Color32::from_rgb(0x7a, 0xb8, 0x8c)
        }
        K::Pool => p.accent,
        K::Cluster => Color32::from_rgb(0xb0, 0x8a, 0xe8),
        K::Vault => Color32::from_rgb(0xe0, 0x8a, 0xb0),
        K::Memory => p.text_faint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip_and_fallback() {
        let c = parse_hex("#5b8cff", Color32::BLACK);
        assert_eq!(to_hex(c), "#5b8cff");
        assert_eq!(parse_hex("bogus", Color32::BLACK), Color32::BLACK);
        assert_eq!(parse_hex("#fff", Color32::BLACK), Color32::BLACK);
    }

    #[test]
    fn palettes_differ_in_luminance() {
        let d = Palette::dark(Color32::from_rgb(0x5b, 0x8c, 0xff));
        let l = Palette::light(Color32::from_rgb(0x5b, 0x8c, 0xff));
        assert!(d.bg.r() < l.bg.r());
        assert!(d.text.r() > l.text.r());
    }

    #[test]
    fn styles_build_for_both_themes() {
        for p in [
            Palette::dark(Color32::from_rgb(0x5b, 0x8c, 0xff)),
            Palette::light(Color32::from_rgb(0x5b, 0x8c, 0xff)),
        ] {
            let s = style_for(&p, 1, 1.0);
            assert!(s.text_styles.contains_key(&TextStyle::Body));
            assert_eq!(s.visuals.panel_fill, p.panel);
        }
    }

    #[test]
    fn extension_colours_are_stable() {
        let p = Palette::dark(Color32::from_rgb(0x5b, 0x8c, 0xff));
        assert_eq!(ext_color(&p, "MKV"), ext_color(&p, "mkv"));
        assert_ne!(ext_color(&p, "mkv"), ext_color(&p, "mp3"));
        assert_eq!(ext_color(&p, "unknownext"), p.text_dim);
    }
}
