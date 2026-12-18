//! Shaped text rasterization.
//!
//! egui's text engine is great for Latin UI, but it does not run a full
//! shaping pass. Annotations, OCR output and clipboard text are therefore
//! rasterized with cosmic-text (HarfRust + fontdb + swash), which gives
//! correct Arabic/Persian/Urdu joining, bidi ordering and system-font fallback.

use cosmic_text::{
    Align, Attrs, Buffer, Color as CosmicColor, Cursor, FontSystem, Metrics, Shaping, SwashCache,
};
use egui::Color32;
use image::{Rgba, RgbaImage};

pub struct TextRenderer {
    font_system: FontSystem,
    swash_cache: SwashCache,
}

pub struct RenderedText {
    pub image: RgbaImage,
    pub rtl: bool,
    /// Caret rectangle inside `image`: x, y, height (bottom of line).
    pub caret: Option<(f32, f32, f32)>,
    pub pad: f32,
    pub line_height: f32,
}

impl TextRenderer {
    pub fn new() -> Self {
        Self {
            font_system: FontSystem::new(),
            swash_cache: SwashCache::new(),
        }
    }

    /// Rasterize text at a pixel size. Returns tightly cropped RGBA with a
    /// small transparent padding so anti-aliased edges are never clipped.
    pub fn render(
        &mut self,
        text: &str,
        size_px: f32,
        color: Color32,
        max_width: f32,
    ) -> RenderedText {
        self.render_ex(text, size_px, color, max_width, None)
    }

    pub fn render_ex(
        &mut self,
        text: &str,
        size_px: f32,
        color: Color32,
        max_width: f32,
        cursor_byte: Option<usize>,
    ) -> RenderedText {
        let size = size_px.clamp(8.0, 256.0);
        let line_height = (size * 1.32).max(size + 2.0);
        let max_width = max_width.clamp(size * 2.0, 16_384.0);
        let metrics = Metrics::new(size, line_height);
        let pad = (size * 0.18).ceil() as f32 + 3.0;

        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(Some(max_width), Some(16_384.0));
        buffer.set_text(text, &Attrs::new(), Shaping::Advanced, Some(Align::Left));
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut content_w = 1.0_f32;
        let mut content_h = line_height;
        for run in buffer.layout_runs() {
            content_w = content_w.max(run.line_w.max(1.0));
            content_h = content_h.max(run.line_top + run.line_height);
        }

        let pad_u = pad as u32;
        let width = (content_w.ceil() as u32).saturating_add(pad_u * 2).max(1);
        let height = (content_h.ceil() as u32).saturating_add(pad_u * 2).max(1);
        let mut image = RgbaImage::new(width, height);

        let cosmic_color = CosmicColor::rgba(color.r(), color.g(), color.b(), color.a());
        let pad_i = pad as i32;
        buffer.draw(
            &mut self.font_system,
            &mut self.swash_cache,
            cosmic_color,
            |x, y, w, h, pixel| {
                let px = x + pad_i;
                let py = y + pad_i;
                if w == 1 && h == 1 {
                    blend(image.get_pixel_mut_checked(px as u32, py as u32), pixel);
                } else {
                    for yy in py..py + h as i32 {
                        for xx in px..px + w as i32 {
                            blend(image.get_pixel_mut_checked(xx as u32, yy as u32), pixel);
                        }
                    }
                }
            },
        );

        let mut caret = None;
        if let Some(cursor) = cursor_byte {
            let (line, index) = line_and_index(text, cursor);
            let c = Cursor::new(line, index);
            for run in buffer.layout_runs() {
                if run.line_i == line {
                    if let Some(x) = run.cursor_position(&c) {
                        caret = Some((x + pad, run.line_top + pad, run.line_height));
                    }
                    break;
                }
            }
            if caret.is_none() {
                caret = Some((pad, pad, line_height));
            }
        }

        RenderedText {
            image,
            rtl: text_is_rtl(text),
            caret,
            pad,
            line_height,
        }
    }

    /// Find the byte index nearest to a point inside the rendered image.
    pub fn hit_test(
        &mut self,
        text: &str,
        size_px: f32,
        max_width: f32,
        x: f32,
        y: f32,
    ) -> usize {
        if text.is_empty() {
            return 0;
        }
        let size = size_px.clamp(8.0, 256.0);
        let line_height = (size * 1.32).max(size + 2.0);
        let max_width = max_width.clamp(size * 2.0, 16_384.0);
        let pad = (size * 0.18).ceil() + 3.0;
        let metrics = Metrics::new(size, line_height);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        buffer.set_size(Some(max_width), Some(16_384.0));
        buffer.set_text(text, &Attrs::new(), Shaping::Advanced, Some(Align::Left));
        buffer.shape_until_scroll(&mut self.font_system, false);
        let Some(hit) = buffer.hit(x - pad, y - pad) else {
            return text.len();
        };
        let mut offset = 0usize;
        for (i, line) in text.split('\n').enumerate() {
            if i == hit.line {
                let idx = hit.index.min(line.len());
                // Snap to a char boundary.
                let mut idx = idx;
                while idx > 0 && !line.is_char_boundary(idx) {
                    idx -= 1;
                }
                return offset + idx;
            }
            offset += line.len() + 1;
        }
        text.len()
    }
}

impl Default for TextRenderer {
    fn default() -> Self {
        Self::new()
    }
}

/// Split a global byte cursor into (line index, byte index inside line).
pub fn line_and_index(text: &str, cursor_byte: usize) -> (usize, usize) {
    let cursor = cursor_byte.min(text.len());
    let mut offset = 0usize;
    for (i, line) in text.split('\n').enumerate() {
        let end = offset + line.len();
        if cursor <= end {
            return (i, cursor.saturating_sub(offset));
        }
        offset = end + 1;
    }
    let lines = text.split('\n').count();
    let last_len = text.rsplit('\n').next().map(|l| l.len()).unwrap_or(0);
    (lines.saturating_sub(1), last_len)
}

fn blend(pixel: Option<&mut Rgba<u8>>, src: CosmicColor) {
    let Some(dst) = pixel else { return };
    let sa = src.a() as f32 / 255.0;
    if sa <= 0.0 {
        return;
    }
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        *dst = Rgba([0, 0, 0, 0]);
        return;
    }
    let mix = |s: u8, d: u8| -> u8 {
        ((s as f32 * sa + d as f32 * da * (1.0 - sa)) / out_a)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    *dst = Rgba([
        mix(src.r(), dst[0]),
        mix(src.g(), dst[1]),
        mix(src.b(), dst[2]),
        (out_a * 255.0).round() as u8,
    ]);
}

pub fn text_is_rtl(text: &str) -> bool {
    for c in text.chars() {
        let u = c as u32;
        let rtl = (0x0590..=0x08FF).contains(&u)
            || (0xFB1D..=0xFDFF).contains(&u)
            || (0xFE70..=0xFEFF).contains(&u)
            || (0x1EE00..=0x1EEFF).contains(&u);
        if rtl {
            return true;
        }
        if c.is_alphabetic() {
            return false;
        }
    }
    false
}

/// Byte index of the previous char boundary before `cursor`.
pub fn prev_boundary(text: &str, cursor: usize) -> usize {
    if cursor == 0 {
        return 0;
    }
    let mut i = cursor.min(text.len()) - 1;
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Byte index of the next char boundary after `cursor`.
pub fn next_boundary(text: &str, cursor: usize) -> usize {
    if cursor >= text.len() {
        return text.len();
    }
    let mut i = cursor + 1;
    while i < text.len() && !text.is_char_boundary(i) {
        i += 1;
    }
    i.min(text.len())
}

/// Byte offset of the start of the line containing `cursor`.
pub fn line_start(text: &str, cursor: usize) -> usize {
    let before = &text[..cursor.min(text.len())];
    before.rfind('\n').map(|i| i + 1).unwrap_or(0)
}

/// Byte offset of the end of the line containing `cursor` (before newline).
pub fn line_end(text: &str, cursor: usize) -> usize {
    let after = &text[cursor.min(text.len())..];
    after.find('\n').map(|i| cursor + i).unwrap_or(text.len())
}
