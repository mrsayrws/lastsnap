//! Monochrome design system: palette, typography, custom vector icons and a
//! small set of hand-painted widgets so the app feels like one product.

use crate::config::ThemeMode;
use egui::{
    pos2, vec2, Align, Align2, Color32, Context, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Galley, Layout, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, TextStyle, Ui, Vec2,
};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub is_dark: bool,
    pub bg: Color32,
    pub panel: Color32,
    pub panel_soft: Color32,
    pub hover: Color32,
    pub active: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub inverse_bg: Color32,
    pub inverse_bg_hover: Color32,
    pub inverse_bg_active: Color32,
    pub inverse_text: Color32,
    pub canvas: Color32,
    pub shadow: Color32,
    pub overlay: Color32,
    pub signal: Color32,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            bg: Color32::from_rgb(9, 9, 11),
            panel: Color32::from_rgb(17, 17, 20),
            panel_soft: Color32::from_rgb(23, 23, 27),
            hover: Color32::from_rgb(30, 30, 35),
            active: Color32::from_rgb(42, 42, 49),
            border: Color32::from_rgb(34, 34, 40),
            border_strong: Color32::from_rgb(58, 58, 68),
            text: Color32::from_rgb(245, 245, 247),
            text_secondary: Color32::from_rgb(163, 163, 174),
            text_muted: Color32::from_rgb(108, 108, 120),
            inverse_bg: Color32::from_rgb(245, 245, 247),
            inverse_bg_hover: Color32::from_rgb(226, 226, 231),
            inverse_bg_active: Color32::from_rgb(205, 205, 212),
            inverse_text: Color32::from_rgb(9, 9, 11),
            canvas: Color32::from_rgb(12, 12, 14),
            shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 130),
            overlay: Color32::from_rgba_unmultiplied(0, 0, 0, 170),
            signal: Color32::from_rgb(255, 69, 58),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg: Color32::from_rgb(244, 244, 246),
            panel: Color32::from_rgb(255, 255, 255),
            panel_soft: Color32::from_rgb(248, 248, 249),
            hover: Color32::from_rgb(237, 237, 240),
            active: Color32::from_rgb(226, 226, 231),
            border: Color32::from_rgb(228, 228, 233),
            border_strong: Color32::from_rgb(201, 201, 209),
            text: Color32::from_rgb(9, 9, 11),
            text_secondary: Color32::from_rgb(82, 82, 92),
            text_muted: Color32::from_rgb(138, 138, 148),
            inverse_bg: Color32::from_rgb(12, 12, 14),
            inverse_bg_hover: Color32::from_rgb(38, 38, 44),
            inverse_bg_active: Color32::from_rgb(60, 60, 68),
            inverse_text: Color32::from_rgb(250, 250, 251),
            canvas: Color32::from_rgb(236, 236, 240),
            shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 40),
            overlay: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
            signal: Color32::from_rgb(225, 48, 38),
        }
    }

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    pub fn alpha(&self, color: Color32, a: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
    }
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

fn install_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let windir = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"));
    let dir = windir.join("Fonts");

    let mut load = |key: &str, file: &str| -> Option<String> {
        let bytes = std::fs::read(dir.join(file)).ok()?;
        fonts
            .font_data
            .insert(key.to_string(), Arc::new(FontData::from_owned(bytes)));
        Some(key.to_string())
    };

    let reg = load("segoe", "segoeui.ttf");
    let semi = load("segoe-sb", "seguisb.ttf").or_else(|| load("segoe-sb", "segoeuib.ttf"));
    let bold_k = load("segoe-bd", "segoeuib.ttf");

    let prop = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    if let Some(k) = &reg {
        let entry = fonts.families.entry(FontFamily::Proportional).or_default();
        entry.insert(0, k.clone());
    }

    let make_family = |first: Option<&String>| -> Vec<String> {
        let mut v = prop.clone();
        if let Some(k) = first {
            v.insert(0, k.clone());
        }
        if let Some(k) = &reg {
            if !v.contains(k) {
                v.push(k.clone());
            }
        }
        v
    };

    fonts.families.insert(
        FontFamily::Name("semibold".into()),
        make_family(semi.as_ref().or(reg.as_ref())),
    );
    fonts.families.insert(
        FontFamily::Name("bold".into()),
        make_family(bold_k.as_ref().or(semi.as_ref()).or(reg.as_ref())),
    );

    ctx.set_fonts(fonts);
}

pub fn apply_theme(ctx: &Context, mode: ThemeMode) -> Palette {
    install_fonts(ctx);
    let pal = Palette::for_mode(mode);

    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(TextStyle::Heading, semibold(28.0));
    style.text_styles.insert(TextStyle::Body, regular(14.0));
    style.text_styles.insert(TextStyle::Button, regular(14.0));
    style.text_styles.insert(TextStyle::Small, regular(12.0));
    style.text_styles.insert(TextStyle::Monospace, mono(12.5));

    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(14.0, 7.0);
    style.spacing.interact_size = vec2(36.0, 34.0);
    style.spacing.combo_width = 200.0;
    style.spacing.scroll = egui::style::ScrollStyle::thin();
    style.spacing.window_margin = egui::Margin::same(14);
    style.animation_time = 0.1;

    let mut visuals = if pal.is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.panel_fill = pal.bg;
    visuals.window_fill = pal.panel;
    visuals.window_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.extreme_bg_color = pal.panel_soft;
    visuals.faint_bg_color = pal.panel_soft;
    visuals.code_bg_color = pal.panel_soft;
    visuals.override_text_color = Some(pal.text);
    visuals.hyperlink_color = pal.text;
    visuals.selection.bg_fill = if pal.is_dark {
        Color32::from_rgba_unmultiplied(245, 245, 247, 60)
    } else {
        Color32::from_rgba_unmultiplied(9, 9, 11, 45)
    };
    visuals.selection.stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.noninteractive.bg_fill = pal.panel;
    visuals.widgets.noninteractive.weak_bg_fill = pal.panel_soft;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal.text_secondary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);
    visuals.widgets.inactive.bg_fill = pal.panel_soft;
    visuals.widgets.inactive.weak_bg_fill = pal.panel_soft;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, pal.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(10);
    visuals.widgets.hovered.bg_fill = pal.hover;
    visuals.widgets.hovered.weak_bg_fill = pal.hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, pal.border_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(10);
    visuals.widgets.hovered.expansion = 0.0;
    visuals.widgets.active.bg_fill = pal.active;
    visuals.widgets.active.weak_bg_fill = pal.active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, pal.border_strong);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.active.corner_radius = CornerRadius::same(10);
    visuals.widgets.active.expansion = 0.0;
    visuals.widgets.open.bg_fill = pal.hover;
    visuals.widgets.open.weak_bg_fill = pal.hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, pal.border_strong);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, pal.text);
    visuals.widgets.open.corner_radius = CornerRadius::same(10);
    visuals.popup_shadow = egui::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: pal.shadow,
    };
    visuals.window_shadow = egui::Shadow {
        offset: [0, 10],
        blur: 30,
        spread: 0,
        color: pal.shadow,
    };
    style.visuals = visuals;
    ctx.set_style(style);
    pal
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Select,
    Pen,
    Arrow,
    Rect,
    Ellipse,
    Highlight,
    Blur,
    Text,
    Step,
    Crop,
    Undo,
    Redo,
    Copy,
    Save,
    Trash,
    Pin,
    Search,
    Check,
    Close,
    Minimize,
    Maximize,
    Restore,
    Ocr,
    Capture,
    Clipboard,
    Settings,
    ChevronDown,
    External,
    Plus,
    Minus,
    ZoomIn,
    ZoomOut,
    Sun,
    Moon,
    Bolt,
    ArrowRight,
    Fit,
    Folder,
    Back,
    Image,
    Lock,
}

pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32, bg: Color32) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), vec2(s, s));
    let w = (s * 0.085).clamp(1.35, 2.2);
    let p = |x: f32, y: f32| pos2(r.left() + x * s, r.top() + y * s);
    let stroke = Stroke::new(w, color);
    let line = |pts: Vec<Pos2>| {
        painter.add(Shape::line(pts, stroke));
    };
    let seg = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([p(a.0, a.1), p(b.0, b.1)], stroke);
    };
    let rect_s = |x0: f32, y0: f32, x1: f32, y1: f32, rad: f32| {
        painter.rect_stroke(
            Rect::from_min_max(p(x0, y0), p(x1, y1)),
            CornerRadius::same((rad * s) as u8),
            stroke,
            StrokeKind::Middle,
        );
    };

    match icon {
        Icon::Select => {
            let pts = vec![
                p(0.28, 0.16),
                p(0.28, 0.78),
                p(0.43, 0.63),
                p(0.54, 0.86),
                p(0.64, 0.81),
                p(0.53, 0.59),
                p(0.74, 0.58),
            ];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Pen => {
            let pts = vec![
                p(0.16, 0.84),
                p(0.25, 0.56),
                p(0.63, 0.18),
                p(0.82, 0.37),
                p(0.44, 0.75),
            ];
            line({
                let mut v = pts.clone();
                v.push(p(0.16, 0.84));
                v
            });
            seg((0.25, 0.56), (0.44, 0.75));
            seg((0.55, 0.26), (0.74, 0.45));
        }
        Icon::Arrow => {
            seg((0.20, 0.80), (0.81, 0.19));
            line(vec![p(0.46, 0.19), p(0.81, 0.19), p(0.81, 0.54)]);
        }
        Icon::Rect => rect_s(0.17, 0.21, 0.83, 0.79, 0.10),
        Icon::Ellipse => {
            let n = 36;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    p(0.5 + 0.33 * a.cos(), 0.5 + 0.33 * a.sin())
                })
                .collect();
            line(pts);
        }
        Icon::Highlight => {
            let pts = vec![p(0.26, 0.73), p(0.64, 0.31)];
            painter.add(Shape::line(pts, Stroke::new(s * 0.16, color)));
            seg((0.18, 0.84), (0.80, 0.84));
        }
        Icon::Blur => {
            let radii = [
                [0.040, 0.066, 0.046],
                [0.068, 0.088, 0.066],
                [0.046, 0.066, 0.042],
            ];
            for (row, rr) in radii.iter().enumerate() {
                for (col, rad) in rr.iter().enumerate() {
                    let c = p(0.27 + col as f32 * 0.23, 0.27 + row as f32 * 0.23);
                    painter.circle_filled(c, s * rad, color);
                }
            }
        }
        Icon::Text => {
            seg((0.23, 0.23), (0.77, 0.23));
            seg((0.50, 0.23), (0.50, 0.79));
            seg((0.37, 0.79), (0.63, 0.79));
        }
        Icon::Step => {
            painter.circle_stroke(r.center(), s * 0.32, stroke);
            painter.text(
                r.center() + vec2(0.0, s * 0.02),
                Align2::CENTER_CENTER,
                "1",
                bold(s * 0.42),
                color,
            );
        }
        Icon::Crop => {
            line(vec![p(0.27, 0.12), p(0.27, 0.73), p(0.88, 0.73)]);
            line(vec![p(0.12, 0.27), p(0.73, 0.27), p(0.73, 0.88)]);
        }
        Icon::Undo | Icon::Redo => {
            let mirror = matches!(icon, Icon::Redo);
            let mx = |x: f32| if mirror { 1.0 - x } else { x };
            let center = p(mx(0.5), 0.54);
            let radius = s * 0.25;
            let n = 26;
            let mut pts = Vec::with_capacity(n + 1);
            for i in 0..=n {
                let deg = 205.0 + 200.0 * (i as f32 / n as f32);
                let ang = deg.to_radians();
                let dx = ang.cos() * radius;
                let dy = ang.sin() * radius;
                let x = if mirror { center.x - dx } else { center.x + dx };
                pts.push(pos2(x, center.y + dy));
            }
            painter.add(Shape::line(pts, stroke));
            // Arrow head at the start of the arc (upper left for undo).
            let tip = p(mx(0.273), 0.435);
            let wing1 = p(mx(0.273), 0.27);
            let wing2 = p(mx(0.43), 0.435);
            line(vec![wing1, tip, wing2]);
        }
        Icon::Copy => {
            rect_s(0.36, 0.16, 0.84, 0.64, 0.07);
            rect_s(0.16, 0.36, 0.64, 0.84, 0.07);
        }
        Icon::Save => {
            seg((0.5, 0.14), (0.5, 0.62));
            line(vec![p(0.33, 0.47), p(0.5, 0.64), p(0.67, 0.47)]);
            line(vec![p(0.16, 0.68), p(0.16, 0.84), p(0.84, 0.84), p(0.84, 0.68)]);
        }
        Icon::Trash => {
            seg((0.15, 0.28), (0.85, 0.28));
            line(vec![p(0.37, 0.28), p(0.37, 0.15), p(0.63, 0.15), p(0.63, 0.28)]);
            line(vec![p(0.23, 0.28), p(0.29, 0.86), p(0.71, 0.86), p(0.77, 0.28)]);
            seg((0.42, 0.40), (0.43, 0.74));
            seg((0.58, 0.40), (0.57, 0.74));
        }
        Icon::Pin => {
            painter.circle_stroke(p(0.5, 0.38), s * 0.22, stroke);
            seg((0.34, 0.54), (0.5, 0.88));
            seg((0.66, 0.54), (0.5, 0.88));
            painter.circle_filled(p(0.5, 0.38), s * 0.075, color);
        }
        Icon::Search => {
            painter.circle_stroke(p(0.44, 0.44), s * 0.24, stroke);
            seg((0.62, 0.62), (0.85, 0.85));
        }
        Icon::Check => {
            line(vec![p(0.18, 0.54), p(0.41, 0.76), p(0.83, 0.26)]);
        }
        Icon::Close => {
            seg((0.24, 0.24), (0.76, 0.76));
            seg((0.76, 0.24), (0.24, 0.76));
        }
        Icon::Minimize => seg((0.22, 0.5), (0.78, 0.5)),
        Icon::Maximize => rect_s(0.22, 0.22, 0.78, 0.78, 0.03),
        Icon::Restore => {
            rect_s(0.16, 0.32, 0.64, 0.80, 0.03);
            line(vec![p(0.36, 0.32), p(0.36, 0.20), p(0.82, 0.20), p(0.82, 0.66), p(0.66, 0.66)]);
        }
        Icon::Ocr => {
            // Viewfinder corners
            line(vec![p(0.14, 0.34), p(0.14, 0.14), p(0.34, 0.14)]);
            line(vec![p(0.66, 0.14), p(0.86, 0.14), p(0.86, 0.34)]);
            line(vec![p(0.86, 0.66), p(0.86, 0.86), p(0.66, 0.86)]);
            line(vec![p(0.34, 0.86), p(0.14, 0.86), p(0.14, 0.66)]);
            seg((0.34, 0.38), (0.66, 0.38));
            seg((0.34, 0.5), (0.66, 0.5));
            seg((0.34, 0.62), (0.55, 0.62));
        }
        Icon::Capture => {
            let c = 0.20;
            let a = 0.14;
            let b = 0.86;
            line(vec![p(a, a + c), p(a, a), p(a + c, a)]);
            line(vec![p(b - c, a), p(b, a), p(b, a + c)]);
            line(vec![p(b, b - c), p(b, b), p(b - c, b)]);
            line(vec![p(a + c, b), p(a, b), p(a, b - c)]);
            painter.circle_stroke(p(0.5, 0.5), s * 0.15, stroke);
            painter.circle_filled(p(0.5, 0.5), s * 0.045, color);
        }
        Icon::Clipboard => {
            rect_s(0.22, 0.18, 0.78, 0.86, 0.09);
            rect_s(0.37, 0.10, 0.63, 0.25, 0.05);
            seg((0.34, 0.42), (0.66, 0.42));
            seg((0.34, 0.55), (0.66, 0.55));
            seg((0.34, 0.68), (0.55, 0.68));
        }
        Icon::Settings => {
            let rows = [(0.26, 0.36), (0.50, 0.64), (0.74, 0.46)];
            for (y, kx) in rows {
                seg((0.14, y), (kx - 0.06, y));
                seg((kx + 0.06, y), (0.86, y));
                painter.circle_filled(p(kx, y), s * 0.075, color);
                painter.circle_filled(p(kx, y), s * 0.03, bg);
            }
        }
        Icon::ChevronDown => {
            line(vec![p(0.26, 0.40), p(0.5, 0.64), p(0.74, 0.40)]);
        }
        Icon::External => {
            line(vec![p(0.44, 0.20), p(0.80, 0.20), p(0.80, 0.56)]);
            seg((0.80, 0.20), (0.42, 0.58));
            line(vec![p(0.36, 0.30), p(0.20, 0.30), p(0.20, 0.80), p(0.70, 0.80), p(0.70, 0.64)]);
        }
        Icon::Plus => {
            seg((0.5, 0.2), (0.5, 0.8));
            seg((0.2, 0.5), (0.8, 0.5));
        }
        Icon::Minus => seg((0.2, 0.5), (0.8, 0.5)),
        Icon::ZoomIn | Icon::ZoomOut => {
            painter.circle_stroke(p(0.44, 0.44), s * 0.25, stroke);
            seg((0.63, 0.63), (0.86, 0.86));
            seg((0.31, 0.44), (0.57, 0.44));
            if matches!(icon, Icon::ZoomIn) {
                seg((0.44, 0.31), (0.44, 0.57));
            }
        }
        Icon::Sun => {
            painter.circle_stroke(p(0.5, 0.5), s * 0.16, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let (dx, dy) = (a.cos(), a.sin());
                painter.line_segment(
                    [
                        p(0.5 + dx * 0.27, 0.5 + dy * 0.27),
                        p(0.5 + dx * 0.37, 0.5 + dy * 0.37),
                    ],
                    stroke,
                );
            }
        }
        Icon::Moon => {
            painter.circle_filled(p(0.5, 0.5), s * 0.32, color);
            painter.circle_filled(pos2(p(0.5, 0.5).x + s * 0.14, p(0.5, 0.5).y - s * 0.12), s * 0.27, bg);
        }
        Icon::Bolt => {
            let pts = vec![
                p(0.58, 0.08),
                p(0.24, 0.54),
                p(0.46, 0.54),
                p(0.38, 0.92),
                p(0.76, 0.44),
                p(0.53, 0.44),
            ];
            painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::ArrowRight => {
            seg((0.16, 0.5), (0.82, 0.5));
            line(vec![p(0.58, 0.26), p(0.84, 0.5), p(0.58, 0.74)]);
        }
        Icon::Fit => {
            rect_s(0.14, 0.20, 0.86, 0.80, 0.08);
            seg((0.28, 0.34), (0.28, 0.30));
            seg((0.28, 0.66), (0.28, 0.70));
            seg((0.72, 0.34), (0.72, 0.30));
            seg((0.72, 0.66), (0.72, 0.70));
            seg((0.32, 0.5), (0.68, 0.5));
        }
        Icon::Folder => {
            line(vec![
                p(0.14, 0.28),
                p(0.40, 0.28),
                p(0.48, 0.38),
                p(0.86, 0.38),
                p(0.86, 0.80),
                p(0.14, 0.80),
                p(0.14, 0.28),
            ]);
        }
        Icon::Back => {
            seg((0.18, 0.5), (0.82, 0.5));
            line(vec![p(0.40, 0.24), p(0.16, 0.5), p(0.40, 0.76)]);
        }
        Icon::Image => {
            rect_s(0.14, 0.20, 0.86, 0.80, 0.08);
            painter.circle_filled(p(0.34, 0.38), s * 0.06, color);
            line(vec![p(0.22, 0.70), p(0.44, 0.50), p(0.58, 0.62), p(0.68, 0.54), p(0.80, 0.68)]);
        }
        Icon::Lock => {
            rect_s(0.22, 0.46, 0.78, 0.86, 0.08);
            let c = p(0.5, 0.46);
            let rad = s * 0.17;
            let mut pts = Vec::new();
            for i in 0..=16 {
                let a = std::f32::consts::PI + std::f32::consts::PI * (i as f32 / 16.0);
                pts.push(pos2(c.x + a.cos() * rad, c.y + a.sin() * rad));
            }
            line(pts);
            painter.circle_filled(p(0.5, 0.65), s * 0.055, color);
        }
    }
}

// ---------------------------------------------------------------------------
// Buttons and custom widgets
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

pub fn draw_centered_label(
    painter: &Painter,
    rect: Rect,
    label: &str,
    font: FontId,
    color: Color32,
    icon: Option<Icon>,
    icon_size: f32,
    gap: f32,
) {
    let galley: Arc<Galley> = painter.layout_no_wrap(label.to_string(), font, color);
    let text_w = galley.size().x;
    let text_h = galley.size().y;
    let icon_w = if icon.is_some() { icon_size + gap } else { 0.0 };
    let total = icon_w + text_w;
    let start_x = rect.center().x - total * 0.5;
    if let Some(ic) = icon {
        let ic_rect = Rect::from_center_size(pos2(start_x + icon_size * 0.5, rect.center().y), vec2(icon_size, icon_size));
        paint_icon(painter, ic_rect, ic, color, Color32::TRANSPARENT);
    }
    let text_pos = pos2(start_x + icon_w, rect.center().y - text_h * 0.5);
    painter.galley(text_pos, galley, color);
}

pub fn button(
    ui: &mut Ui,
    pal: &Palette,
    label: &str,
    icon: Option<Icon>,
    kind: ButtonKind,
    min_width: f32,
    height: f32,
) -> Response {
    let text_font = semibold(13.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), text_font.clone(), pal.text);
    let icon_size = 16.0;
    let gap = if icon.is_some() { 8.0 } else { 0.0 };
    let natural = galley.size().x + gap + if icon.is_some() { icon_size } else { 0.0 } + 34.0;
    let width = min_width.max(natural);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let radius = CornerRadius::same((height * 0.28).min(12.0) as u8);

    let (fill, stroke_col, fg) = match kind {
        ButtonKind::Primary => {
            let f = if pressed {
                pal.inverse_bg_active
            } else if hovered {
                pal.inverse_bg_hover
            } else {
                pal.inverse_bg
            };
            (f, Color32::TRANSPARENT, pal.inverse_text)
        }
        ButtonKind::Secondary => {
            let f = if pressed {
                pal.active
            } else if hovered {
                pal.hover
            } else {
                pal.panel_soft
            };
            (f, pal.border, pal.text)
        }
        ButtonKind::Ghost => {
            let f = if pressed {
                pal.active
            } else if hovered {
                pal.hover
            } else {
                Color32::TRANSPARENT
            };
            (f, Color32::TRANSPARENT, if hovered { pal.text } else { pal.text_secondary })
        }
        ButtonKind::Danger => {
            let f = if pressed {
                pal.active
            } else if hovered {
                pal.hover
            } else {
                pal.panel_soft
            };
            (f, pal.border, pal.signal)
        }
    };

    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, radius, fill);
    }
    if stroke_col != Color32::TRANSPARENT {
        painter.rect_stroke(rect, radius, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);
    }
    draw_centered_label(painter, rect, label, text_font, fg, icon, icon_size, 8.0);
    resp
}

pub fn icon_button(ui: &mut Ui, pal: &Palette, icon: Icon, active: bool, size: f32, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let radius = CornerRadius::same((size * 0.28).min(10.0) as u8);

    let (fill, fg, bg) = if active {
        (pal.inverse_bg, pal.inverse_text, pal.inverse_bg)
    } else if pressed {
        (pal.active, pal.text, pal.active)
    } else if hovered {
        (pal.hover, pal.text, pal.hover)
    } else {
        (Color32::TRANSPARENT, pal.text_secondary, pal.panel)
    };
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, radius, fill);
    }
    let icon_rect = Rect::from_center_size(rect.center(), vec2(size * 0.52, size * 0.52));
    paint_icon(painter, icon_rect, icon, fg, bg);
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

pub fn text_button(ui: &mut Ui, pal: &Palette, label: &str, icon: Option<Icon>, color: Color32) -> Response {
    let font = semibold(13.0);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), color);
    let icon_w = if icon.is_some() { 16.0 + 7.0 } else { 0.0 };
    let width = galley.size().x + icon_w + 20.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    let radius = CornerRadius::same(9);
    let (fill, fg) = if resp.is_pointer_button_down_on() {
        (pal.active, color)
    } else if resp.hovered() {
        (pal.hover, color)
    } else {
        (Color32::TRANSPARENT, color)
    };
    if fill != Color32::TRANSPARENT {
        painter.rect_filled(rect, radius, fill);
    }
    draw_centered_label(painter, rect, label, font, fg, icon, 15.0, 7.0);
    resp
}

/// Apple-style switch. Returns true when the value changed.
pub fn toggle(ui: &mut Ui, pal: &Palette, value: &mut bool) -> bool {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let changed = resp.clicked();
    if changed {
        *value = !*value;
    }
    let t = ui.ctx().animate_bool_with_time(resp.id, *value, 0.12);
    let painter = ui.painter();
    let track = if *value {
        pal.inverse_bg
    } else if resp.hovered() {
        pal.border_strong
    } else {
        pal.active
    };
    let track_rect = rect.shrink2(vec2(1.0, 2.0));
    painter.rect_filled(track_rect, CornerRadius::same(11), track);
    let knob_x = egui::lerp((track_rect.left() + 10.5)..=(track_rect.right() - 10.5), t);
    let knob_col = if *value { pal.inverse_text } else { pal.text_secondary };
    painter.circle_filled(pos2(knob_x, track_rect.center().y), 8.0, knob_col);
    changed
}

/// Segmented control. Returns true if the selection changed.
pub fn segmented(ui: &mut Ui, pal: &Palette, options: &[&str], selected: &mut usize, width: f32, height: f32) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same((height * 0.32) as u8), pal.panel_soft);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same((height * 0.32) as u8),
        Stroke::new(1.0_f32, pal.border),
        StrokeKind::Inside,
    );
    let n = options.len().max(1);
    let inner = rect.shrink(3.0);
    let seg_w = inner.width() / n as f32;
    let mut changed = false;
    for (i, label) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(pos2(inner.left() + seg_w * i as f32, inner.top()), vec2(seg_w, inner.height()));
        let id = ui.id().with(("seg", label, i));
        let resp = ui.interact(seg_rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() && *selected != i {
            *selected = i;
            changed = true;
        }
        let painter = ui.painter();
        if *selected == i {
            painter.rect_filled(seg_rect, CornerRadius::same((height * 0.24) as u8), pal.inverse_bg);
        } else if resp.hovered() {
            painter.rect_filled(seg_rect, CornerRadius::same((height * 0.24) as u8), pal.hover);
        }
        let fg = if *selected == i {
            pal.inverse_text
        } else {
            pal.text_secondary
        };
        painter.text(seg_rect.center(), Align2::CENTER_CENTER, *label, semibold(12.5), fg);
    }
    changed
}

/// Small, non-interactive keycap showing a shortcut.
pub fn keycap(ui: &mut Ui, pal: &Palette, text: &str) -> Response {
    let font = semibold(11.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), pal.text_secondary);
    let w = galley.size().x + 14.0;
    let h = 22.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), pal.panel_soft);
    painter.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0_f32, pal.border), StrokeKind::Inside);
    painter.galley(pos2(rect.center().x - galley.size().x * 0.5, rect.center().y - galley.size().y * 0.5), galley, pal.text_secondary);
    resp
}

/// A horizontal row inside the title bar with keycap hints.
pub fn keycap_row(ui: &mut Ui, pal: &Palette, keys: &[&str]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (i, k) in keys.iter().enumerate() {
            if i > 0 {
                ui.label(egui::RichText::new("+").color(pal.text_muted).size(11.0));
            }
            keycap(ui, pal, k);
        }
    });
}

pub fn badge(ui: &mut Ui, pal: &Palette, text: &str, icon: Option<Icon>, dark_fill: bool) {
    let font = semibold(11.5);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font.clone(), pal.text);
    let icon_w = if icon.is_some() { 14.0 + 6.0 } else { 0.0 };
    let w = galley.size().x + icon_w + 18.0;
    let h = 24.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let painter = ui.painter();
    let (fill, stroke, fg, icon_col) = if dark_fill {
        (pal.inverse_bg, Color32::TRANSPARENT, pal.inverse_text, pal.inverse_text)
    } else {
        (pal.panel_soft, pal.border, pal.text_secondary, pal.text_secondary)
    };
    painter.rect_filled(rect, CornerRadius::same(12), fill);
    if stroke != Color32::TRANSPARENT {
        painter.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0_f32, stroke), StrokeKind::Inside);
    }
    draw_centered_label(painter, rect, text, font, fg, icon, 13.0, 6.0);
    let _ = icon_col;
}

pub fn vspace(ui: &mut Ui, h: f32) {
    ui.add_space(h);
}

pub fn hline(ui: &mut Ui, pal: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0_f32, pal.border));
}

/// Soft, subtle radial glow used behind hero artwork.
pub fn soft_glow(painter: &Painter, center: Pos2, radius: f32, color: Color32, layers: u32) {
    for i in 0..layers {
        let t = i as f32 / layers as f32;
        let r = radius * (1.0 - t * 0.72);
        let a = (color.a() as f32 * (0.10 + 0.90 * t * t)) as u8;
        painter.circle_filled(center, r, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a));
    }
}

/// Draw the LastSnap mark (white rounded tile, black camera).
pub fn paint_logo(painter: &Painter, rect: Rect, pal: &Palette) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), vec2(s, s));
    let tile = r.shrink(s * 0.02);
    let tile_col = if pal.is_dark { pal.text } else { Color32::from_rgb(12, 12, 14) };
    let ink = if pal.is_dark { Color32::from_rgb(10, 10, 12) } else { Color32::WHITE };
    painter.rect_filled(tile, CornerRadius::same((s * 0.24) as u8), tile_col);
    let body = Rect::from_min_max(
        pos2(r.left() + s * 0.215, r.top() + s * 0.36),
        pos2(r.left() + s * 0.785, r.top() + s * 0.73),
    );
    painter.rect_filled(body, CornerRadius::same((s * 0.09) as u8), ink);
    // Top bump
    painter.rect_filled(
        Rect::from_min_max(
            pos2(r.left() + s * 0.36, r.top() + s * 0.275),
            pos2(r.left() + s * 0.64, r.top() + s * 0.42),
        ),
        CornerRadius::same((s * 0.05) as u8),
        ink,
    );
    let lens = pos2(r.left() + s * 0.5, r.top() + s * 0.55);
    painter.circle_filled(lens, s * 0.115, tile_col);
    painter.circle_filled(lens, s * 0.064, ink);
    painter.circle_filled(lens, s * 0.03, tile_col);
    painter.circle_filled(pos2(r.left() + s * 0.69, r.top() + s * 0.425), s * 0.02, tile_col);
}

/// Shared frame for cards.
pub fn card_frame(pal: &Palette, radius: u8, margin: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(pal.panel)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(radius))
        .inner_margin(egui::Margin::same(margin))
}

/// Helper to hit-test a row and get a hover highlight.
pub fn interactive_row(ui: &mut Ui, height: f32, id: egui::Id) -> (Rect, Response) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let _ = id;
    (rect, resp)
}

pub fn wrap_text(painter: &Painter, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    painter.layout(text.to_string(), font, color, max_width)
}

/// Column helper: center content horizontally with a max width.
pub fn centered_column<R>(ui: &mut Ui, max_width: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let avail = ui.available_width();
    let w = avail.min(max_width);
    let pad = ((avail - w) * 0.5).max(0.0);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width(w);
            add(ui)
        })
        .inner
    })
    .inner
}

pub fn vec2_zero() -> Vec2 {
    vec2(0.0, 0.0)
}

pub fn align_left_middle(pos: Pos2, _h: f32) -> Pos2 {
    pos
}

#[allow(dead_code)]
pub fn _unused(_: Align, _: Layout, _: TextStyle) {}
