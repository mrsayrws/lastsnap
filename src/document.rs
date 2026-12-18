use crate::text::TextRenderer;
use egui::{pos2, vec2, Color32, Pos2, Rect, Vec2};
use image::{imageops, Rgba, RgbaImage};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub enum Annotation {
    Pen {
        points: Vec<Pos2>,
        color: Color32,
        width: f32,
    },
    Arrow {
        from: Pos2,
        to: Pos2,
        color: Color32,
        width: f32,
    },
    Rect {
        rect: Rect,
        color: Color32,
        width: f32,
    },
    Ellipse {
        rect: Rect,
        color: Color32,
        width: f32,
    },
    Highlight {
        rect: Rect,
        color: Color32,
    },
    Blur {
        rect: Rect,
        strength: f32,
    },
    Text {
        pos: Pos2,
        text: String,
        size: f32,
        color: Color32,
        background: bool,
    },
    Step {
        pos: Pos2,
        number: u32,
        color: Color32,
        size: f32,
    },
}

impl Annotation {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Pen { .. } => "Pen",
            Self::Arrow { .. } => "Arrow",
            Self::Rect { .. } => "Rectangle",
            Self::Ellipse { .. } => "Ellipse",
            Self::Highlight { .. } => "Highlight",
            Self::Blur { .. } => "Blur",
            Self::Text { .. } => "Text",
            Self::Step { .. } => "Step",
        }
    }

    pub fn translate(&mut self, delta: Vec2) {
        match self {
            Self::Pen { points, .. } => {
                for p in points {
                    *p += delta;
                }
            }
            Self::Arrow { from, to, .. } => {
                *from += delta;
                *to += delta;
            }
            Self::Rect { rect, .. }
            | Self::Ellipse { rect, .. }
            | Self::Highlight { rect, .. }
            | Self::Blur { rect, .. } => {
                *rect = rect.translate(delta);
            }
            Self::Text { pos, .. } | Self::Step { pos, .. } => {
                *pos += delta;
            }
        }
    }

    pub fn bounds(&self) -> Rect {
        match self {
            Self::Pen {
                points,
                width,
                color: _,
            } => {
                if points.is_empty() {
                    return Rect::NOTHING;
                }
                let mut r = Rect::from_points(points);
                r = r.expand(*width * 0.5 + 3.0);
                r
            }
            Self::Arrow {
                from,
                to,
                width,
                color: _,
            } => {
                let mut r = Rect::from_two_pos(*from, *to);
                r = r.expand(*width * 2.0 + 8.0);
                r
            }
            Self::Rect {
                rect,
                width,
                color: _,
            }
            | Self::Ellipse {
                rect,
                width,
                color: _,
            } => rect.expand(*width * 0.5 + 2.0),
            Self::Highlight { rect, .. } | Self::Blur { rect, .. } => *rect,
            Self::Text {
                pos,
                text,
                size,
                ..
            } => text_box(*pos, text, *size),
            Self::Step { pos, size, .. } => {
                Rect::from_center_size(*pos, vec2(*size, *size)).expand(2.0)
            }
        }
    }

    pub fn set_color(&mut self, new_color: Color32) {
        match self {
            Self::Pen { color, .. }
            | Self::Arrow { color, .. }
            | Self::Rect { color, .. }
            | Self::Ellipse { color, .. }
            | Self::Highlight { color, .. }
            | Self::Text { color, .. }
            | Self::Step { color, .. } => *color = new_color,
            Self::Blur { .. } => {}
        }
    }

    pub fn color(&self) -> Option<Color32> {
        match self {
            Self::Pen { color, .. }
            | Self::Arrow { color, .. }
            | Self::Rect { color, .. }
            | Self::Ellipse { color, .. }
            | Self::Highlight { color, .. }
            | Self::Text { color, .. }
            | Self::Step { color, .. } => Some(*color),
            Self::Blur { .. } => None,
        }
    }
}

#[derive(Clone)]
struct Snapshot {
    base: Arc<RgbaImage>,
    annotations: Vec<Annotation>,
}

pub struct Document {
    pub base: Arc<RgbaImage>,
    pub annotations: Vec<Annotation>,
    pub title: String,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    pub modified: bool,
}

impl Document {
    pub fn new(image: RgbaImage, title: impl Into<String>) -> Self {
        Self {
            base: Arc::new(image),
            annotations: Vec::new(),
            title: title.into(),
            undo: Vec::new(),
            redo: Vec::new(),
            modified: false,
        }
    }

    pub fn width(&self) -> u32 {
        self.base.width()
    }

    pub fn height(&self) -> u32 {
        self.base.height()
    }

    pub fn size(&self) -> Vec2 {
        vec2(self.width() as f32, self.height() as f32)
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            base: self.base.clone(),
            annotations: self.annotations.clone(),
        }
    }

    pub fn push_undo(&mut self) {
        self.undo.push(self.snapshot());
        if self.undo.len() > 40 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.modified = true;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo.pop() else {
            return false;
        };
        self.redo.push(self.snapshot());
        self.base = prev.base;
        self.annotations = prev.annotations;
        self.modified = true;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo.pop() else {
            return false;
        };
        self.undo.push(self.snapshot());
        self.base = next.base;
        self.annotations = next.annotations;
        self.modified = true;
        true
    }

    pub fn add(&mut self, annotation: Annotation) {
        self.push_undo();
        self.annotations.push(annotation);
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.annotations.len() {
            self.push_undo();
            self.annotations.remove(index);
        }
    }

    pub fn hit_test(&self, point: Pos2) -> Option<usize> {
        self.annotations
            .iter()
            .enumerate()
            .rev()
            .find(|(_, a)| a.bounds().contains(point))
            .map(|(i, _)| i)
    }

    pub fn crop(&mut self, rect: Rect) {
        let x = rect.min.x.floor().max(0.0) as u32;
        let y = rect.min.y.floor().max(0.0) as u32;
        let w = rect.width().round().max(1.0) as u32;
        let h = rect.height().round().max(1.0) as u32;
        let w = w.min(self.width().saturating_sub(x)).max(1);
        let h = h.min(self.height().saturating_sub(y)).max(1);
        if w < 2 || h < 2 {
            return;
        }
        self.push_undo();
        let cropped = imageops::crop_imm(&*self.base, x, y, w, h).to_image();
        self.base = Arc::new(cropped);
        let delta = vec2(-(x as f32), -(y as f32));
        for a in &mut self.annotations {
            a.translate(delta);
        }
        let new_rect = Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32));
        self.annotations
            .retain(|a| a.bounds().intersects(new_rect));
    }

    pub fn compose(&self, text_renderer: &mut TextRenderer) -> RgbaImage {
        let mut out = (*self.base).clone();
        for annotation in &self.annotations {
            draw_annotation(&mut out, annotation, text_renderer);
        }
        out
    }

    pub fn thumbnail(&self, max_w: u32, max_h: u32) -> RgbaImage {
        let w = self.width();
        let h = self.height();
        if w == 0 || h == 0 {
            return RgbaImage::new(1, 1);
        }
        let scale = (max_w as f32 / w as f32)
            .min(max_h as f32 / h as f32)
            .min(1.0);
        let tw = ((w as f32 * scale).round() as u32).max(1);
        let th = ((h as f32 * scale).round() as u32).max(1);
        imageops::resize(&*self.base, tw, th, imageops::FilterType::Triangle)
    }

    pub fn save_png(&self, path: &Path, text_renderer: &mut TextRenderer) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let image = self.compose(text_renderer);
        image.save_with_format(path, image::ImageFormat::Png)?;
        Ok(())
    }
}

fn text_box(pos: Pos2, text: &str, size: f32) -> Rect {
    let lines: Vec<&str> = text.lines().collect();
    let line_count = lines.len().max(1);
    let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1);
    let width = (longest as f32 * size * 0.56).clamp(size * 2.0, size * 60.0);
    let height = line_count as f32 * size * 1.32;
    let rtl = crate::text::text_is_rtl(text);
    let min_x = if rtl { pos.x - width } else { pos.x };
    Rect::from_min_size(pos2(min_x, pos.y), vec2(width, height))
}

fn draw_annotation(img: &mut RgbaImage, annotation: &Annotation, text_renderer: &mut TextRenderer) {
    match annotation {
        Annotation::Pen {
            points,
            color,
            width,
        } => {
            for pair in points.windows(2) {
                draw_line(img, pair[0], pair[1], *width, *color);
            }
            if points.len() == 1 {
                draw_circle(img, points[0], *width * 0.5, *color);
            }
        }
        Annotation::Arrow {
            from,
            to,
            color,
            width,
        } => draw_arrow(img, *from, *to, *width, *color),
        Annotation::Rect {
            rect,
            color,
            width,
        } => {
            let r = normalized(*rect);
            draw_line(img, r.left_top(), r.right_top(), *width, *color);
            draw_line(img, r.right_top(), r.right_bottom(), *width, *color);
            draw_line(img, r.right_bottom(), r.left_bottom(), *width, *color);
            draw_line(img, r.left_bottom(), r.left_top(), *width, *color);
        }
        Annotation::Ellipse {
            rect,
            color,
            width,
        } => {
            let r = normalized(*rect);
            let center = r.center();
            let rx = r.width() * 0.5;
            let ry = r.height() * 0.5;
            let steps = (((rx + ry) * 0.9) as i32).clamp(24, 720);
            let mut prev = pos2(center.x + rx, center.y);
            for i in 1..=steps {
                let a = i as f32 / steps as f32 * std::f32::consts::TAU;
                let p = pos2(center.x + rx * a.cos(), center.y + ry * a.sin());
                draw_line(img, prev, p, *width, *color);
                prev = p;
            }
        }
        Annotation::Highlight { rect, color } => {
            let r = normalized(*rect);
            fill_rect(img, r, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 70));
        }
        Annotation::Blur { rect, strength } => {
            pixelate(img, normalized(*rect), *strength);
        }
        Annotation::Text {
            pos,
            text,
            size,
            color,
            background,
        } => {
            if text.trim().is_empty() {
                return;
            }
            let max_width = (img.width() as f32 - pos.x.abs() - 12.0).max(*size * 3.0);
            let rendered = text_renderer.render(text, *size, *color, max_width);
            let tw = rendered.image.width() as f32;
            let th = rendered.image.height() as f32;
            let x = if rendered.rtl { pos.x - tw } else { pos.x };
            let y = pos.y;
            if *background {
                // Light ink gets a dark scrim and dark ink gets a light one,
                // so the text always stays readable over any screenshot.
                let bg = if luminance(*color) > 0.62 {
                    Color32::from_rgba_unmultiplied(10, 10, 12, 185)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 205)
                };
                let pad = 7.0;
                fill_rounded_rect(
                    img,
                    Rect::from_min_size(pos2(x - pad, y - pad), vec2(tw + pad * 2.0, th + pad * 2.0)),
                    8.0,
                    bg,
                );
            }
            blend_image(img, &rendered.image, x.round() as i32, y.round() as i32);
        }
        Annotation::Step {
            pos,
            number,
            color,
            size,
        } => {
            let radius = *size * 0.5;
            draw_circle(img, *pos, radius, *color);
            let fg = if luminance(*color) > 0.6 {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            let rendered = text_renderer.render(&number.to_string(), *size * 0.58, fg, *size);
            let x = pos.x - rendered.image.width() as f32 * 0.5;
            let y = pos.y - rendered.image.height() as f32 * 0.5;
            blend_image(img, &rendered.image, x.round() as i32, y.round() as i32);
        }
    }
}

fn normalized(rect: Rect) -> Rect {
    Rect::from_min_max(
        pos2(rect.min.x.min(rect.max.x), rect.min.y.min(rect.max.y)),
        pos2(rect.min.x.max(rect.max.x), rect.min.y.max(rect.max.y)),
    )
}

fn draw_arrow(img: &mut RgbaImage, from: Pos2, to: Pos2, width: f32, color: Color32) {
    let delta = to - from;
    let len = delta.length();
    if len < 1.0 {
        return;
    }
    let dir = delta / len;
    let head_len = (width * 4.0).clamp(12.0, 48.0);
    let head_w = head_len * 0.56;
    let base = to - dir * head_len;
    draw_line(img, from, base + dir * (width * 0.2), width, color);
    let perp = vec2(-dir.y, dir.x);
    fill_triangle(
        img,
        to,
        base + perp * head_w,
        base - perp * head_w,
        color,
    );
}

fn draw_line(img: &mut RgbaImage, a: Pos2, b: Pos2, width: f32, color: Color32) {
    let delta = b - a;
    let dist = delta.length();
    let steps = (dist * 2.0).ceil() as i32;
    let r = (width * 0.5).max(0.5);
    if steps <= 0 {
        draw_circle(img, a, r, color);
        return;
    }
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        draw_circle(img, a + delta * t, r, color);
    }
}

fn draw_circle(img: &mut RgbaImage, center: Pos2, radius: f32, color: Color32) {
    let r = radius.max(0.5);
    let x0 = (center.x - r).floor() as i32;
    let x1 = (center.x + r).ceil() as i32;
    let y0 = (center.y - r).floor() as i32;
    let y1 = (center.y + r).ceil() as i32;
    let r2 = r * r;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - center.x;
            let dy = y as f32 + 0.5 - center.y;
            if dx * dx + dy * dy <= r2 {
                blend_pixel(img, x, y, color);
            }
        }
    }
}

fn fill_rect(img: &mut RgbaImage, rect: Rect, color: Color32) {
    let x0 = rect.min.x.floor().max(0.0) as i32;
    let y0 = rect.min.y.floor().max(0.0) as i32;
    let x1 = rect.max.x.ceil().min(img.width() as f32) as i32;
    let y1 = rect.max.y.ceil().min(img.height() as f32) as i32;
    for y in y0..y1 {
        for x in x0..x1 {
            blend_pixel(img, x, y, color);
        }
    }
}

fn fill_rounded_rect(img: &mut RgbaImage, rect: Rect, radius: f32, color: Color32) {
    let x0 = rect.min.x.floor().max(0.0) as i32;
    let y0 = rect.min.y.floor().max(0.0) as i32;
    let x1 = rect.max.x.ceil().min(img.width() as f32) as i32;
    let y1 = rect.max.y.ceil().min(img.height() as f32) as i32;
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    for y in y0..y1 {
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let cx = px.clamp(rect.min.x + r, rect.max.x - r);
            let cy = py.clamp(rect.min.y + r, rect.max.y - r);
            let dx = px - cx;
            let dy = py - cy;
            if dx * dx + dy * dy <= r * r {
                blend_pixel(img, x, y, color);
            }
        }
    }
}

fn fill_triangle(img: &mut RgbaImage, a: Pos2, b: Pos2, c: Pos2, color: Color32) {
    let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as i32;
    let max_x = a.x.max(b.x).max(c.x).ceil().min(img.width() as f32) as i32;
    let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as i32;
    let max_y = a.y.max(b.y).max(c.y).ceil().min(img.height() as f32) as i32;
    let area = edge(a, b, c);
    if area.abs() < 0.001 {
        return;
    }
    for y in min_y..max_y {
        for x in min_x..max_x {
            let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
            let w0 = edge(b, c, p) / area;
            let w1 = edge(c, a, p) / area;
            let w2 = edge(a, b, p) / area;
            if w0 >= -0.002 && w1 >= -0.002 && w2 >= -0.002 {
                blend_pixel(img, x, y, color);
            }
        }
    }
}

fn edge(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn pixelate(img: &mut RgbaImage, rect: Rect, strength: f32) {
    let x0 = rect.min.x.floor().max(0.0) as u32;
    let y0 = rect.min.y.floor().max(0.0) as u32;
    let x1 = rect.max.x.ceil().min(img.width() as f32) as u32;
    let y1 = rect.max.y.ceil().min(img.height() as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let block = strength.clamp(3.0, 80.0) as u32;
    let mut by = y0;
    while by < y1 {
        let mut bx = x0;
        while bx < x1 {
            let bw = block.min(x1 - bx);
            let bh = block.min(y1 - by);
            let mut sum = [0u64; 3];
            let mut count = 0u64;
            for y in by..by + bh {
                for x in bx..bx + bw {
                    let p = img.get_pixel(x, y);
                    sum[0] += p[0] as u64;
                    sum[1] += p[1] as u64;
                    sum[2] += p[2] as u64;
                    count += 1;
                }
            }
            if count > 0 {
                let avg = [
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                ];
                for y in by..by + bh {
                    for x in bx..bx + bw {
                        let p = img.get_pixel_mut(x, y);
                        p[0] = avg[0];
                        p[1] = avg[1];
                        p[2] = avg[2];
                    }
                }
            }
            bx += block;
        }
        by += block;
    }
}

fn blend_image(dst: &mut RgbaImage, src: &RgbaImage, ox: i32, oy: i32) {
    for y in 0..src.height() {
        for x in 0..src.width() {
            let p = src.get_pixel(x, y);
            if p[3] == 0 {
                continue;
            }
            blend_pixel(dst, ox + x as i32, oy + y as i32, Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]));
        }
    }
}

fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, color: Color32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let a = color.a() as f32 / 255.0;
    if a <= 0.0 {
        return;
    }
    // `Color32` already stores premultiplied channels, so this is a standard
    // premultiplied "source over" blend. Multiplying by alpha again here would
    // darken translucent fills (highlights, text backgrounds, glyph edges).
    let dst = img.get_pixel_mut(x as u32, y as u32);
    let da = dst[3] as f32 / 255.0;
    let out_a = a + da * (1.0 - a);
    if out_a <= 0.0 {
        *dst = Rgba([0, 0, 0, 0]);
        return;
    }
    let mix = |s: u8, d: u8| -> u8 {
        ((s as f32 + d as f32 * da * (1.0 - a)) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    *dst = Rgba([
        mix(color.r(), dst[0]),
        mix(color.g(), dst[1]),
        mix(color.b(), dst[2]),
        (out_a * 255.0).round() as u8,
    ]);
}

fn luminance(color: Color32) -> f32 {
    (0.2126 * color.r() as f32 + 0.7152 * color.g() as f32 + 0.0722 * color.b() as f32) / 255.0
}
