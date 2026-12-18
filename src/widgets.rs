//! Shaped text input / display widgets.
//!
//! egui cannot shape Arabic, so editable fields that may hold user text are
//! painted by hand from cosmic-text output. That keeps typing, joining and
//! bidi ordering correct in Arabic, English and mixed text.

use crate::text::{
    line_end, line_start, next_boundary, prev_boundary, TextRenderer,
};
use crate::theme::{regular, semibold, Palette};
use egui::{
    pos2, vec2, Color32, ColorImage, CornerRadius, CursorIcon, Event, Key, Pos2,
    Rect, Response, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2,
};
use std::hash::{Hash, Hasher};
use std::time::Duration;

pub struct ShapedInputState {
    pub text: String,
    pub cursor: usize,
    pub submitted: bool,
    pub cancelled: bool,
    /// Ctrl+A / double-click selects everything; the next edit replaces it.
    pub select_all: bool,
    cache_key: u64,
    texture: Option<TextureHandle>,
    caret: Option<(f32, f32, f32)>,
    image_size: Vec2,
    pad: f32,
    rendered_width: f32,
    valid: bool,
}

impl Default for ShapedInputState {
    fn default() -> Self {
        Self::new()
    }
}

impl ShapedInputState {
    pub fn new() -> Self {
        Self {
            text: String::new(),
            cursor: 0,
            submitted: false,
            cancelled: false,
            select_all: false,
            cache_key: 0,
            texture: None,
            caret: None,
            image_size: Vec2::ZERO,
            pad: 0.0,
            rendered_width: 0.0,
            valid: false,
        }
    }

    pub fn with_text(text: &str) -> Self {
        let mut s = Self::new();
        s.set_text(text);
        s
    }

    pub fn set_text(&mut self, text: &str) {
        self.text = text.to_string();
        self.cursor = self.text.len();
        self.select_all = false;
        self.valid = false;
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.select_all = false;
        self.valid = false;
    }

    pub fn cursor_reset(&mut self) {
        self.cursor = self.text.len();
    }
}

pub struct ShapedInputOpts<'a> {
    pub id: egui::Id,
    pub width: f32,
    pub min_height: f32,
    pub max_height: f32,
    pub font_size: f32,
    pub text_color: Color32,
    pub fill: Color32,
    pub border: Color32,
    pub border_focus: Color32,
    pub placeholder: &'a str,
    pub multiline: bool,
    pub padding: Vec2,
    pub radius: u8,
    pub request_focus: bool,
}

impl<'a> ShapedInputOpts<'a> {
    pub fn new(id: egui::Id, pal: &Palette, width: f32) -> Self {
        Self {
            id,
            width,
            min_height: 38.0,
            max_height: 38.0,
            font_size: 14.0,
            text_color: pal.text,
            fill: pal.panel_soft,
            border: pal.border,
            border_focus: pal.text_secondary,
            placeholder: "",
            multiline: false,
            padding: vec2(11.0, 8.0),
            radius: 10,
            request_focus: false,
        }
    }
}

fn hash_rendered(text: &str, size: f32, color: Color32, width: f32) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    size.to_bits().hash(&mut h);
    color.to_array().hash(&mut h);
    width.to_bits().hash(&mut h);
    h.finish()
}

pub fn shaped_input(
    ui: &mut Ui,
    renderer: &mut TextRenderer,
    state: &mut ShapedInputState,
    opts: ShapedInputOpts<'_>,
) -> Response {
    state.submitted = false;
    state.cancelled = false;

    let pad_y = opts.padding.y;
    let pad_x = opts.padding.x;
    let wrap_w = (opts.width - pad_x * 2.0).max(opts.font_size * 2.5);

    let key = hash_rendered(&state.text, opts.font_size, opts.text_color, wrap_w);
    if !state.valid || state.cache_key != key {
        let rendered = renderer.render_ex(
            &state.text,
            opts.font_size,
            opts.text_color,
            wrap_w,
            Some(state.cursor.min(state.text.len())),
        );
        let img = &rendered.image;
        let color_image = ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        );
        state.texture = Some(ui.ctx().load_texture(
            format!("shaped-{}", opts.id.value()),
            color_image,
            TextureOptions::LINEAR,
        ));
        state.image_size = vec2(img.width() as f32, img.height() as f32);
        state.caret = rendered.caret;
        state.pad = rendered.pad;
        state.rendered_width = wrap_w;
        state.cache_key = key;
        state.valid = true;
    }

    let single_h = opts.min_height;
    let desired_h = if opts.multiline {
        (state.image_size.y + pad_y * 2.0)
            .clamp(opts.min_height, opts.max_height)
    } else {
        single_h
    };
    let (rect, mut response) = ui.allocate_exact_size(vec2(opts.width, desired_h), Sense::click());
    response = response.on_hover_cursor(CursorIcon::Text);
    if opts.request_focus || (response.clicked() && !response.has_focus()) {
        response.request_focus();
    }
    let focused = response.has_focus();
    if !focused {
        state.select_all = false;
    }

    // ---- Text editing events ------------------------------------------------
    if focused {
        let events = ui.input(|i| i.events.clone());
        let mut changed = false;
        let rtl = crate::text::text_is_rtl(&state.text);

        for ev in events {
            match ev {
                Event::Text(s) => {
                    if !s.is_empty() && !s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
                        let mut s = s;
                        if !opts.multiline {
                            s = s.replace('\n', " ");
                        }
                        if state.select_all {
                            state.text.clear();
                            state.cursor = 0;
                            state.select_all = false;
                        }
                        let c = state.cursor.min(state.text.len());
                        state.text.insert_str(c, &s);
                        state.cursor = c + s.len();
                        changed = true;
                    }
                }
                Event::Paste(s) => {
                    let mut s = s;
                    if !opts.multiline {
                        s = s.replace(['\n', '\r'], " ");
                    }
                    if state.select_all {
                        state.text.clear();
                        state.cursor = 0;
                        state.select_all = false;
                    }
                    let c = state.cursor.min(state.text.len());
                    state.text.insert_str(c, &s);
                    state.cursor = c + s.len();
                    changed = true;
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => match key {
                    Key::A if (modifiers.ctrl || modifiers.command) && !modifiers.alt => {
                        if !state.text.is_empty() {
                            state.select_all = true;
                            state.cursor = state.text.len();
                        }
                    }
                    Key::Backspace => {
                        if state.select_all {
                            state.text.clear();
                            state.cursor = 0;
                            state.select_all = false;
                            changed = true;
                        } else {
                            let c = state.cursor.min(state.text.len());
                            let p = prev_boundary(&state.text, c);
                            if p < c {
                                state.text.replace_range(p..c, "");
                                state.cursor = p;
                                changed = true;
                            }
                        }
                    }
                    Key::Delete => {
                        if state.select_all {
                            state.text.clear();
                            state.cursor = 0;
                            state.select_all = false;
                            changed = true;
                        } else {
                            let c = state.cursor.min(state.text.len());
                            let n = next_boundary(&state.text, c);
                            if n > c {
                                state.text.replace_range(c..n, "");
                                changed = true;
                            }
                        }
                    }
                    Key::ArrowLeft => {
                        state.select_all = false;
                        state.cursor = if rtl {
                            next_boundary(&state.text, state.cursor)
                        } else {
                            prev_boundary(&state.text, state.cursor)
                        };
                    }
                    Key::ArrowRight => {
                        state.select_all = false;
                        state.cursor = if rtl {
                            prev_boundary(&state.text, state.cursor)
                        } else {
                            next_boundary(&state.text, state.cursor)
                        };
                    }
                    Key::Home => {
                        state.select_all = false;
                        state.cursor = line_start(&state.text, state.cursor);
                    }
                    Key::End => {
                        state.select_all = false;
                        state.cursor = line_end(&state.text, state.cursor);
                    }
                    Key::ArrowUp if opts.multiline => {
                        state.select_all = false;
                        state.cursor = move_line(&state.text, state.cursor, false);
                    }
                    Key::ArrowDown if opts.multiline => {
                        state.select_all = false;
                        state.cursor = move_line(&state.text, state.cursor, true);
                    }
                    Key::Enter => {
                        if modifiers.ctrl || modifiers.command {
                            state.submitted = true;
                        } else if opts.multiline {
                            if state.select_all {
                                state.text.clear();
                                state.cursor = 0;
                                state.select_all = false;
                            }
                            let c = state.cursor.min(state.text.len());
                            state.text.insert(c, '\n');
                            state.cursor = c + 1;
                            changed = true;
                        } else {
                            state.submitted = true;
                        }
                    }
                    Key::Escape => {
                        if state.select_all {
                            state.select_all = false;
                        } else {
                            state.cancelled = true;
                        }
                    }
                    Key::V if modifiers.ctrl || modifiers.command => {
                        // Some backends deliver Ctrl+V as a key event rather than Paste.
                        // Event::Paste normally fires as well, so this is a safety net.
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        if changed {
            state.cursor = state.cursor.min(state.text.len());
            state.valid = false;
            ui.ctx().request_repaint();
        }
    }

    // ---- Re-render if text or cursor changed --------------------------------
    if !state.valid {
        let rendered = renderer.render_ex(
            &state.text,
            opts.font_size,
            opts.text_color,
            wrap_w,
            Some(state.cursor.min(state.text.len())),
        );
        let img = &rendered.image;
        let color_image = ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        );
        if let Some(tex) = &mut state.texture {
            tex.set(color_image, TextureOptions::LINEAR);
        } else {
            state.texture = Some(ui.ctx().load_texture(
                format!("shaped-{}", opts.id.value()),
                color_image,
                TextureOptions::LINEAR,
            ));
        }
        state.image_size = vec2(img.width() as f32, img.height() as f32);
        state.caret = rendered.caret;
        state.pad = rendered.pad;
        state.cache_key = hash_rendered(&state.text, opts.font_size, opts.text_color, wrap_w);
        state.valid = true;
    }

    // Click positions the caret.
    let inner = rect.shrink2(vec2(pad_x, pad_y));
    let scroll_x = compute_scroll_x(state, inner.width(), focused);
    let scroll_y = compute_scroll_y(state, inner.height(), opts.multiline, focused);
    if response.clicked() || response.double_clicked() {
        if let Some(ptr) = response.interact_pointer_pos() {
            let lx = ptr.x - inner.left() - scroll_x - state.pad;
            let ly = ptr.y - inner.top() - scroll_y - state.pad;
            state.cursor = renderer.hit_test(&state.text, opts.font_size, wrap_w, lx, ly);
            state.select_all = false;
            if response.double_clicked() && !state.text.is_empty() {
                state.select_all = true;
                state.cursor = state.text.len();
            }
            state.valid = false;
            response.request_focus();
        }
    }

    // ---- Paint ---------------------------------------------------------------
    let painter = ui.painter().clone();
    let border = if focused { opts.border_focus } else { opts.border };
    painter.rect_filled(rect, CornerRadius::same(opts.radius), opts.fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(opts.radius),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let clip = ui.painter().with_clip_rect(rect.shrink(1.0));
    if state.text.is_empty() && !opts.placeholder.is_empty() {
        let pos = pos2(rect.left() + pad_x, rect.center().y - 9.0);
        clip.text(
            pos,
            egui::Align2::LEFT_TOP,
            opts.placeholder,
            regular(opts.font_size),
            ui.visuals().weak_text_color().gamma_multiply(0.9),
        );
    } else if let Some(tex) = &state.texture {
        let img_rect = Rect::from_min_size(
            pos2(inner.left() + scroll_x, inner.top() + scroll_y),
            state.image_size,
        );
        if focused && state.select_all {
            let sel = img_rect.expand2(vec2(2.0, 1.0));
            clip.rect_filled(
                sel,
                CornerRadius::same(4),
                ui.visuals().selection.bg_fill.gamma_multiply(0.42),
            );
        }
        clip.image(
            tex.id(),
            img_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        if focused {
            if let Some((cx, cy, ch)) = state.caret {
                let x = inner.left() + scroll_x + cx;
                let y = inner.top() + scroll_y + cy + 1.0;
                let h = (ch - 3.0).max(8.0);
                let blink = (ui.input(|i| i.time) * 1.7).fract() < 0.58;
                if blink && x >= rect.left() && x <= rect.right() {
                    clip.line_segment(
                        [pos2(x, y), pos2(x, y + h)],
                        Stroke::new(1.7_f32, opts.text_color),
                    );
                }
                ui.ctx().request_repaint_after(Duration::from_millis(220));
            }
        }
    }

    response
}

fn compute_scroll_x(state: &ShapedInputState, avail_w: f32, focused: bool) -> f32 {
    if !focused {
        return 0.0;
    }
    let Some((cx, _, _)) = state.caret else {
        return 0.0;
    };
    let px = state.pad + cx;
    let content_w = state.image_size.x;
    let max_scroll = 0.0_f32.min(avail_w - content_w);
    if px > avail_w - 8.0 {
        (avail_w - 8.0 - px).max(max_scroll)
    } else if px < 8.0 {
        (8.0 - px).min(0.0)
    } else {
        0.0
    }
}

fn compute_scroll_y(state: &ShapedInputState, avail_h: f32, multiline: bool, focused: bool) -> f32 {
    if !multiline || !focused {
        return 0.0;
    }
    let Some((_, cy, ch)) = state.caret else {
        return 0.0;
    };
    let bottom = state.pad + cy + ch;
    let content_h = state.image_size.y;
    if bottom > avail_h - 2.0 {
        (avail_h - 2.0 - bottom).max(0.0_f32.min(avail_h - content_h))
    } else {
        0.0
    }
}

fn move_line(text: &str, cursor: usize, down: bool) -> usize {
    let cursor = cursor.min(text.len());
    let start = line_start(text, cursor);
    let end = line_end(text, cursor);
    let col = cursor - start;
    let lines: Vec<&str> = text.split('\n').collect();
    let cur_line = text[..start].matches('\n').count();
    let target_line = if down {
        if cur_line + 1 >= lines.len() {
            return cursor;
        }
        cur_line + 1
    } else {
        if cur_line == 0 {
            return cursor;
        }
        cur_line - 1
    };
    let _ = end;
    let mut target_offset = 0usize;
    for (i, line) in lines.iter().enumerate() {
        if i == target_line {
            let mut idx = col.min(line.len());
            while idx > 0 && !line.is_char_boundary(idx) {
                idx -= 1;
            }
            return target_offset + idx;
        }
        target_offset += line.len() + 1;
    }
    cursor
}

// ---------------------------------------------------------------------------
// Shaped read-only text block (for OCR output, clipboard previews, notes)
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct ShapedBlock {
    key: u64,
    texture: Option<TextureHandle>,
    size: Vec2,
    rtl: bool,
    valid: bool,
}

impl ShapedBlock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn invalidate(&mut self) {
        self.valid = false;
    }

    /// Ensure the texture exists. Returns the texture handle and size.
    pub fn ensure(
        &mut self,
        ctx: &egui::Context,
        renderer: &mut TextRenderer,
        id: egui::Id,
        text: &str,
        font_size: f32,
        color: Color32,
        max_width: f32,
    ) -> Option<(TextureHandle, Vec2, bool)> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        id.hash(&mut h);
        text.hash(&mut h);
        font_size.to_bits().hash(&mut h);
        color.to_array().hash(&mut h);
        max_width.to_bits().hash(&mut h);
        let key = h.finish();
        if !self.valid || self.key != key {
            let rendered = renderer.render(text, font_size, color, max_width);
            let img = &rendered.image;
            let color_image = ColorImage::from_rgba_unmultiplied(
                [img.width() as usize, img.height() as usize],
                img.as_raw(),
            );
            let tex = ctx.load_texture(format!("block-{}", id.value()), color_image, TextureOptions::LINEAR);
            self.texture = Some(tex);
            self.size = vec2(img.width() as f32, img.height() as f32);
            self.rtl = rendered.rtl;
            self.key = key;
            self.valid = true;
        }
        self.texture
            .as_ref()
            .map(|t| (t.clone(), self.size, self.rtl))
    }
}

/// Draw a shaped block into `ui` at the current cursor. Returns the size used.
pub fn show_shaped_block(
    ui: &mut Ui,
    ctx: &egui::Context,
    renderer: &mut TextRenderer,
    block: &mut ShapedBlock,
    id: egui::Id,
    text: &str,
    font_size: f32,
    color: Color32,
    max_width: f32,
) -> Vec2 {
    if text.trim().is_empty() {
        return Vec2::ZERO;
    }
    let Some((tex, size, _rtl)) = block.ensure(ctx, renderer, id, text, font_size, color, max_width) else {
        return Vec2::ZERO;
    };
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().image(
        tex.id(),
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    size
}

// ---------------------------------------------------------------------------
// Misc helpers
// ---------------------------------------------------------------------------

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut s: String = text.chars().take(max_chars).collect();
    s.push('…');
    s
}

pub fn text_preview_for_display(text: &str, max_chars: usize) -> String {
    let cleaned = text.replace('\r', "");
    let mut out = truncate_chars(&cleaned, max_chars);
    if cleaned.chars().count() > max_chars {
        out.push_str("\n\n…");
    }
    out
}

pub fn rgba_texture(
    ctx: &egui::Context,
    id: impl Into<String>,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Option<TextureHandle> {
    if width == 0 || height == 0 || rgba.len() < (width * height * 4) as usize {
        return None;
    }
    let img = ColorImage::from_rgba_unmultiplied([width as usize, height as usize], rgba);
    let name = id.into();
    Some(ctx.load_texture(name, img, TextureOptions::LINEAR))
}

pub fn centered_text(ui: &mut Ui, text: &str, font: egui::FontId, color: Color32, width: f32) {
    let galley = ui.painter().layout(text.to_string(), font, color, width);
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color);
}

pub fn heading(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(semibold(24.0))
            .color(pal.text),
    );
}

pub fn subheading(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(regular(13.5))
            .color(pal.text_secondary),
    );
}

pub fn section_label(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .font(semibold(10.5))
            .color(pal.text_muted),
    );
}

pub fn small_hint(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.label(egui::RichText::new(text).font(regular(12.0)).color(pal.text_muted));
}

#[allow(dead_code)]
pub fn _pos2(x: f32, y: f32) -> Pos2 {
    pos2(x, y)
}
