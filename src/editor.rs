//! Screenshot editor: canvas, tools, inspector and OCR panel.

use crate::clipboard::ClipboardStore;
use crate::config::Config;
use crate::document::{Annotation, Document};
use crate::ocr::{self, OcrLanguage, OcrResult};
use crate::text::TextRenderer;
use crate::theme::{
    button, icon_button, mono, paint_icon, regular, semibold, toggle,
    ButtonKind, Icon, Palette,
};
use crate::widgets::{
    section_label, shaped_input, show_shaped_block, text_preview_for_display, ShapedBlock,
    ShapedInputOpts, ShapedInputState,
};
use crossbeam_channel::Receiver;
use egui::{
    pos2, vec2, Align, Align2, Color32, ColorImage, Context, CornerRadius, CursorIcon, Id,
    Key, Layout, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, UiBuilder, Vec2,
};
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const COLOR_SWATCHES: [Color32; 4] = [
    Color32::from_rgb(255, 255, 255),
    Color32::from_rgb(198, 198, 204),
    Color32::from_rgb(26, 26, 30),
    Color32::from_rgb(255, 69, 58),
];

pub const HIGHLIGHT_SWATCHES: [Color32; 4] = [
    Color32::from_rgb(245, 245, 247),
    Color32::from_rgb(250, 204, 21),
    Color32::from_rgb(96, 165, 250),
    Color32::from_rgb(255, 69, 58),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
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
}

impl Tool {
    const ALL: [Tool; 10] = [
        Tool::Select,
        Tool::Pen,
        Tool::Arrow,
        Tool::Rect,
        Tool::Ellipse,
        Tool::Highlight,
        Tool::Blur,
        Tool::Text,
        Tool::Step,
        Tool::Crop,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Pen => "Pen",
            Tool::Arrow => "Arrow",
            Tool::Rect => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Highlight => "Highlight",
            Tool::Blur => "Blur",
            Tool::Text => "Text",
            Tool::Step => "Step",
            Tool::Crop => "Crop",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Tool::Select => Icon::Select,
            Tool::Pen => Icon::Pen,
            Tool::Arrow => Icon::Arrow,
            Tool::Rect => Icon::Rect,
            Tool::Ellipse => Icon::Ellipse,
            Tool::Highlight => Icon::Highlight,
            Tool::Blur => Icon::Blur,
            Tool::Text => Icon::Text,
            Tool::Step => Icon::Step,
            Tool::Crop => Icon::Crop,
        }
    }

    fn hotkey(self) -> &'static str {
        match self {
            Tool::Select => "V",
            Tool::Pen => "P",
            Tool::Arrow => "A",
            Tool::Rect => "R",
            Tool::Ellipse => "O",
            Tool::Highlight => "H",
            Tool::Blur => "B",
            Tool::Text => "T",
            Tool::Step => "N",
            Tool::Crop => "C",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Select => "Click an annotation to select it · Delete removes it",
            Tool::Pen => "Drag to draw freehand",
            Tool::Arrow => "Drag from tail to tip",
            Tool::Rect => "Drag to draw a rectangle",
            Tool::Ellipse => "Drag to draw an ellipse",
            Tool::Highlight => "Drag to highlight an area",
            Tool::Blur => "Drag over sensitive information to pixelate it",
            Tool::Text => "Click the image, then type in the panel",
            Tool::Step => "Click to drop a numbered marker",
            Tool::Crop => "Drag a crop area, then press Enter to apply",
        }
    }
}

pub enum DragState {
    Pen { points: Vec<Pos2> },
    Arrow { from: Pos2, to: Pos2 },
    Rect { from: Pos2, to: Pos2 },
    Ellipse { from: Pos2, to: Pos2 },
    Highlight { from: Pos2, to: Pos2 },
    Blur { from: Pos2, to: Pos2 },
}

pub struct TextDraft {
    pub pos: Pos2,
    pub input: ShapedInputState,
    pub id: Id,
    pub focus_requested: bool,
}

pub struct Toast {
    pub text: String,
    pub at: Instant,
    pub error: bool,
}

pub struct EditorState {
    pub doc: Document,
    composed_tex: Option<TextureHandle>,
    pub composed_img: image::RgbaImage,
    pub tool: Tool,
    pub color: Color32,
    pub highlight_color: Color32,
    pub stroke: f32,
    pub blur_strength: f32,
    pub font_size: f32,
    pub text_bg: bool,
    pub step_size: f32,
    pub steps: u32,
    pub drag: Option<DragState>,
    pub selected: Option<usize>,
    pub crop_rect: Option<Rect>,
    pub crop_start: Option<Pos2>,
    pub draft: Option<TextDraft>,
    pub zoom_factor: f32,
    pub pan: Vec2,
    ocr_rx: Option<Receiver<anyhow::Result<OcrResult>>>,
    pub ocr: Option<OcrResult>,
    pub ocr_running: bool,
    pub ocr_error: Option<String>,
    pub ocr_stale: bool,
    pub show_boxes: bool,
    /// OCR language override for this editor. `None` means automatic.
    pub ocr_lang: Option<String>,
    pending_lang_scan: bool,
    ocr_block: ShapedBlock,
    pub toast: Option<Toast>,
    pub last_cursor_img: Option<Pos2>,
    auto_copied_ocr: bool,
}

fn timestamp_name() -> String {
    format!("LastSnap_{}.png", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"))
}

fn unique_path(mut path: PathBuf) -> PathBuf {
    if !path.exists() {
        return path;
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("LastSnap").to_string();
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("png").to_string();
    let parent = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    for i in 2..10_000 {
        path = parent.join(format!("{}-{}.{}", stem, i, ext));
        if !path.exists() {
            return path;
        }
    }
    path
}

impl EditorState {
    pub fn new(
        ctx: &Context,
        doc: Document,
        renderer: &mut TextRenderer,
        config: &Config,
        langs: &[OcrLanguage],
    ) -> Self {
        let composed_img = doc.compose(renderer);
        let composed_tex = upload_image(ctx, "editor-composed", &composed_img);
        let mut ed = Self {
            doc,
            composed_tex: Some(composed_tex),
            composed_img,
            tool: Tool::Select,
            color: COLOR_SWATCHES[3],
            highlight_color: HIGHLIGHT_SWATCHES[1],
            stroke: 4.0,
            blur_strength: 14.0,
            font_size: 30.0,
            text_bg: true,
            step_size: 34.0,
            steps: 0,
            drag: None,
            selected: None,
            crop_rect: None,
            crop_start: None,
            draft: None,
            zoom_factor: 1.0,
            pan: Vec2::ZERO,
            ocr_rx: None,
            ocr: None,
            ocr_running: false,
            ocr_error: None,
            ocr_stale: false,
            show_boxes: config.show_ocr_boxes,
            ocr_lang: config.ocr_language.clone().filter(|t| !t.is_empty()),
            pending_lang_scan: false,
            ocr_block: ShapedBlock::new(),
            toast: None,
            last_cursor_img: None,
            auto_copied_ocr: false,
        };
        if config.auto_save {
            if let Ok(path) = ed.save_to(config.save_dir_path(), renderer, None) {
                ed.set_toast(format!("Saved  ·  {}", short_path(&path)), false);
            }
        }
        ed.start_ocr(renderer, config, langs);
        ed
    }

    pub fn set_toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            at: Instant::now(),
            error,
        });
    }

    pub fn refresh_composed(&mut self, ctx: &Context, renderer: &mut TextRenderer) {
        crate::debug_log("editor: refresh_composed begin");
        let img = self.doc.compose(renderer);
        crate::debug_log("editor: refresh_composed composed");
        let color_image = ColorImage::from_rgba_unmultiplied(
            [img.width() as usize, img.height() as usize],
            img.as_raw(),
        );
        if let Some(tex) = &mut self.composed_tex {
            tex.set(color_image, TextureOptions::LINEAR);
        } else {
            self.composed_tex = Some(ctx.load_texture(
                "editor-composed",
                color_image,
                TextureOptions::LINEAR,
            ));
        }
        self.composed_img = img;
        if let Some(idx) = self.selected {
            if idx >= self.doc.annotations.len() {
                self.selected = None;
            }
        }
        self.ocr_stale = true;
    }

    pub fn start_ocr(&mut self, renderer: &mut TextRenderer, _config: &Config, langs: &[OcrLanguage]) {
        if self.ocr_running {
            return;
        }
        crate::debug_log(&format!("editor: start_ocr manual={:?}", self.ocr_lang));
        let img = self.doc.compose(renderer);
        let manual = self.ocr_lang.clone().filter(|t| !t.is_empty());
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (w, h) = (img.width(), img.height());
        if manual.is_none() && langs.len() > 1 {
            let candidates: Vec<String> = langs.iter().take(4).map(|l| l.tag.clone()).collect();
            ocr::spawn_recognize_auto(img.into_raw(), w, h, candidates, tx);
        } else {
            let lang = manual.or_else(|| ocr::pick_auto(langs));
            ocr::spawn_recognize(img.into_raw(), w, h, lang, tx);
        }
        self.ocr_rx = Some(rx);
        self.ocr_running = true;
        self.ocr_error = None;
        self.ocr_stale = false;
    }

    fn poll_ocr(&mut self, ctx: &Context, config: &Config, clipboard: &mut ClipboardStore) {
        let Some(rx) = &self.ocr_rx else { return };
        match rx.try_recv() {
            Ok(Ok(result)) => {
                crate::debug_log(&format!("editor: ocr done lang={} ms={}", result.language, result.elapsed_ms));
                let auto = config.ocr_auto_copy && !self.auto_copied_ocr && !result.text.trim().is_empty();
                self.ocr = Some(result);
                self.ocr_running = false;
                self.ocr_rx = None;
                self.ocr_error = None;
                self.ocr_block.invalidate();
                if auto {
                    self.auto_copied_ocr = true;
                    if let Some(res) = &self.ocr {
                        let text = res.text.clone();
                        if clipboard.copy_text(&text) {
                            self.set_toast("Text recognized and copied", false);
                        }
                    }
                }
            }
            Ok(Err(e)) => {
                self.ocr_running = false;
                self.ocr_rx = None;
                self.ocr_error = Some(e.to_string());
            }
            Err(crossbeam_channel::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
            Err(crossbeam_channel::TryRecvError::Disconnected) => {
                self.ocr_running = false;
                self.ocr_rx = None;
                self.ocr_error = Some("OCR worker stopped unexpectedly.".to_string());
            }
        }
    }

    pub fn save_to(&self, dir: PathBuf, renderer: &mut TextRenderer, path: Option<PathBuf>) -> anyhow::Result<PathBuf> {
        let path = match path {
            Some(p) => p,
            None => unique_path(dir.join(timestamp_name())),
        };
        self.doc.save_png(&path, renderer)?;
        Ok(path)
    }

    pub fn finish_draft(&mut self, ctx: &Context, renderer: &mut TextRenderer, commit: bool) {
        let Some(draft) = self.draft.take() else { return };
        ctx.memory_mut(|m| m.surrender_focus(draft.id));
        if !commit {
            return;
        }
        let text = draft.input.text.trim().to_string();
        crate::debug_log(&format!(
            "editor: finish_draft commit={} text={:?} cps={:x?}",
            commit,
            text,
            text.chars().map(|c| c as u32).collect::<Vec<_>>()
        ));
        if text.is_empty() {
            return;
        }
        self.doc.add(Annotation::Text {
            pos: draft.pos,
            text,
            size: self.font_size,
            color: self.color,
            background: self.text_bg,
        });
        self.refresh_composed(ctx, renderer);
        self.selected = None;
    }

    pub fn switch_tool(&mut self, ctx: &Context, renderer: &mut TextRenderer, tool: Tool) {
        crate::debug_log(&format!("editor: switch_tool {:?} (was {:?})", tool, self.tool));
        if self.tool == tool {
            return;
        }
        self.finish_draft(ctx, renderer, true);
        self.tool = tool;
        self.drag = None;
        if tool != Tool::Crop {
            self.crop_rect = None;
            self.crop_start = None;
        }
        if tool != Tool::Select {
            self.selected = None;
        }
    }

    pub fn apply_crop(&mut self, ctx: &Context, renderer: &mut TextRenderer) {
        let Some(rect) = self.crop_rect else { return };
        let w = rect.width().round();
        let h = rect.height().round();
        if w < 4.0 || h < 4.0 {
            return;
        }
        self.doc.crop(rect);
        self.crop_rect = None;
        self.crop_start = None;
        self.selected = None;
        self.ocr_block.invalidate();
        self.refresh_composed(ctx, renderer);
        self.set_toast(format!("Cropped to {} × {}", self.doc.width(), self.doc.height()), false);
    }
}

fn upload_image(
    ctx: &Context,
    name: &str,
    img: &image::RgbaImage,
) -> TextureHandle {
    let color_image = ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    ctx.load_texture(name, color_image, TextureOptions::LINEAR)
}

fn short_path(path: &std::path::Path) -> String {
    let s = path.to_string_lossy().to_string();
    if s.chars().count() <= 46 {
        return s;
    }
    let tail: String = s.chars().rev().take(43).collect::<String>().chars().rev().collect();
    format!("…{}", tail)
}

pub struct EditorAction {
    pub close: bool,
}

fn vline(ui: &mut Ui, pal: &Palette, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, height), Sense::hover());
    ui.painter()
        .vline(rect.center().x, rect.y_range(), Stroke::new(1.0_f32, pal.border));
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub fn show_editor(
    ui: &mut Ui,
    ctx: &Context,
    pal: &Palette,
    ed: &mut EditorState,
    renderer: &mut TextRenderer,
    config: &Config,
    langs: &[OcrLanguage],
    clipboard: &mut ClipboardStore,
) -> EditorAction {
    ed.poll_ocr(ctx, config, clipboard);
    let mut close = false;

    // ---- Keyboard shortcuts -------------------------------------------------
    let mut key_undo = false;
    let mut key_redo = false;
    let mut key_copy = false;
    let mut key_save = false;
    let mut key_save_as = false;
    let mut key_delete = false;
    let mut key_escape = false;
    let mut key_enter = false;
    let mut key_tool: Option<Tool> = None;

    if ed.draft.is_none() {
        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            let shift = i.modifiers.shift;
            let alt = i.modifiers.alt;
            if ctrl && !shift && i.key_pressed(Key::Z) {
                key_undo = true;
            }
            if (ctrl && shift && i.key_pressed(Key::Z)) || (ctrl && !shift && i.key_pressed(Key::Y)) {
                key_redo = true;
            }
            // egui-winit converts Ctrl+C into an `Event::Copy` instead of a
            // key event, so listen for both (deduplicated to one copy).
            if (ctrl && !shift && i.key_pressed(Key::C))
                || i.events.iter().any(|e| matches!(e, egui::Event::Copy))
            {
                key_copy = true;
            }
            // Ctrl+Shift+S is the global capture hotkey, so Save As uses
            // Ctrl+Shift+E instead.
            if ctrl && shift && i.key_pressed(Key::E) {
                key_save_as = true;
            } else if ctrl && !shift && i.key_pressed(Key::S) {
                key_save = true;
            }
            if !ctrl && !alt && (i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace)) {
                key_delete = true;
            }
            if i.key_pressed(Key::Escape) {
                key_escape = true;
            }
            if i.key_pressed(Key::Enter) {
                key_enter = true;
            }
            if !ctrl && !alt && !shift {
                for tool in Tool::ALL {
                    let key = match tool {
                        Tool::Select => Key::V,
                        Tool::Pen => Key::P,
                        Tool::Arrow => Key::A,
                        Tool::Rect => Key::R,
                        Tool::Ellipse => Key::O,
                        Tool::Highlight => Key::H,
                        Tool::Blur => Key::B,
                        Tool::Text => Key::T,
                        Tool::Step => Key::N,
                        Tool::Crop => Key::C,
                    };
                    if i.key_pressed(key) {
                        key_tool = Some(tool);
                    }
                }
            }
        });
    }

    if key_escape {
        if ed.draft.is_none() {
            if ed.tool == Tool::Crop && ed.crop_rect.is_some() {
                ed.crop_rect = None;
                ed.crop_start = None;
            } else if ed.tool != Tool::Select {
                ed.switch_tool(ctx, renderer, Tool::Select);
            } else {
                close = true;
            }
        }
    }
    if let Some(tool) = key_tool {
        ed.switch_tool(ctx, renderer, tool);
    }
    if key_undo && ed.doc.undo() {
        ed.refresh_composed(ctx, renderer);
        ed.ocr_block.invalidate();
    }
    if key_redo && ed.doc.redo() {
        ed.refresh_composed(ctx, renderer);
        ed.ocr_block.invalidate();
    }
    if key_delete {
        if let Some(idx) = ed.selected.take() {
            ed.doc.remove(idx);
            ed.refresh_composed(ctx, renderer);
            ed.ocr_block.invalidate();
            ed.set_toast("Annotation removed", false);
        }
    }
    if key_enter && ed.tool == Tool::Crop && ed.crop_rect.is_some() {
        ed.apply_crop(ctx, renderer);
    }
    if key_copy {
        let (w, h) = (ed.composed_img.width(), ed.composed_img.height());
        if clipboard.copy_image(ed.composed_img.as_raw(), w, h) {
            ed.set_toast("Image copied to clipboard", false);
        } else {
            ed.set_toast("Could not access the clipboard", true);
        }
    }
    if key_save {
        match ed.save_to(config.save_dir_path(), renderer, None) {
            Ok(path) => ed.set_toast(format!("Saved  ·  {}", short_path(&path)), false),
            Err(e) => ed.set_toast(format!("Save failed: {}", e), true),
        }
    }
    if key_save_as {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG image", &["png"])
            .set_file_name(timestamp_name())
            .set_directory(config.save_dir_path())
            .save_file()
        {
            let path = if path.extension().is_none() {
                path.with_extension("png")
            } else {
                path
            };
            match ed.save_to(config.save_dir_path(), renderer, Some(path)) {
                Ok(p) => ed.set_toast(format!("Saved  ·  {}", short_path(&p)), false),
                Err(e) => ed.set_toast(format!("Save failed: {}", e), true),
            }
        }
    }

    // ---- Toolbar ------------------------------------------------------------
    let full = ui.available_rect_before_wrap();
    let bar_h = 54.0_f32.min(full.height());
    let bar_rect = Rect::from_min_size(full.min, vec2(full.width(), bar_h));
    ui.painter().rect_filled(bar_rect, 0, pal.panel);
    ui.painter().hline(
        bar_rect.x_range(),
        bar_rect.max.y - 0.5,
        Stroke::new(1.0_f32, pal.border),
    );

    let mut pick_tool: Option<Tool> = None;
    let mut do_undo = false;
    let mut do_redo = false;
    let mut do_copy = false;
    let mut do_save = false;

    ui.scope_builder(
        UiBuilder::new()
            .max_rect(bar_rect.shrink2(vec2(12.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.set_clip_rect(bar_rect);
            ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
            if icon_button(ui, pal, Icon::Back, false, 34.0, "Back (Esc)").clicked() {
                close = true;
            }
            ui.add_space(4.0);
            for tool in Tool::ALL {
                let active = ed.tool == tool;
                if icon_button(
                    ui,
                    pal,
                    tool.icon(),
                    active,
                    34.0,
                    &format!("{} ({})", tool.name(), tool.hotkey()),
                )
                .clicked()
                {
                    pick_tool = Some(tool);
                }
            }
            ui.add_space(4.0);
            vline(ui, pal, 22.0);
            ui.add_space(8.0);
            ui.label(
                RichText::new(truncate(&ed.doc.title, 24))
                    .font(semibold(13.0))
                    .color(pal.text),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(format!("{} × {}", ed.doc.width(), ed.doc.height()))
                    .font(mono(11.5))
                    .color(pal.text_muted),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if button(
                    ui,
                    pal,
                    "Save",
                    Some(Icon::Save),
                    ButtonKind::Secondary,
                    0.0,
                    34.0,
                )
                .on_hover_text("Save PNG to your LastSnap folder (Ctrl+S)")
                .clicked()
                {
                    do_save = true;
                }
                if button(ui, pal, "Copy", Some(Icon::Copy), ButtonKind::Primary, 0.0, 34.0)
                    .on_hover_text("Copy the finished image (Ctrl+C)")
                    .clicked()
                {
                    do_copy = true;
                }
                ui.add_space(4.0);
                vline(ui, pal, 20.0);
                ui.add_space(4.0);
                if icon_button(ui, pal, Icon::Redo, false, 34.0, "Redo (Ctrl+Shift+Z)").clicked() {
                    do_redo = true;
                }
                if icon_button(ui, pal, Icon::Undo, false, 34.0, "Undo (Ctrl+Z)").clicked() {
                    do_undo = true;
                }
            });
        },
    );

    if let Some(tool) = pick_tool {
        ed.switch_tool(ctx, renderer, tool);
    }
    if do_undo && ed.doc.undo() {
        ed.refresh_composed(ctx, renderer);
        ed.ocr_block.invalidate();
    }
    if do_redo && ed.doc.redo() {
        ed.refresh_composed(ctx, renderer);
        ed.ocr_block.invalidate();
    }
    if do_copy {
        let (w, h) = (ed.composed_img.width(), ed.composed_img.height());
        if clipboard.copy_image(ed.composed_img.as_raw(), w, h) {
            ed.set_toast("Image copied to clipboard", false);
        } else {
            ed.set_toast("Could not access the clipboard", true);
        }
    }
    if do_save {
        match ed.save_to(config.save_dir_path(), renderer, None) {
            Ok(path) => ed.set_toast(format!("Saved  ·  {}", short_path(&path)), false),
            Err(e) => ed.set_toast(format!("Save failed: {}", e), true),
        }
    }

    // ---- Body: canvas + inspector ------------------------------------------
    let body = ui.available_rect_before_wrap();
    let inspector_w = 306.0_f32.min((body.width() * 0.42).max(272.0));
    let canvas_rect = Rect::from_min_max(body.min, pos2(body.max.x - inspector_w, body.max.y));
    let inspector_rect = Rect::from_min_max(pos2(canvas_rect.max.x, body.min.y), body.max);

    ui.painter().rect_filled(inspector_rect, 0, pal.panel);
    ui.painter().vline(
        inspector_rect.left(),
        inspector_rect.y_range(),
        Stroke::new(1.0_f32, pal.border),
    );

    show_canvas(ui, ctx, pal, ed, renderer, canvas_rect);
    show_inspector(
        ui,
        ctx,
        pal,
        ed,
        renderer,
        config,
        langs,
        clipboard,
        inspector_rect,
    );

    EditorAction { close }
}

fn clamp_img(p: Pos2, w: f32, h: f32) -> Pos2 {
    pos2(p.x.clamp(0.0, w), p.y.clamp(0.0, h))
}

fn norm_rect(a: Pos2, b: Pos2, w: f32, h: f32) -> Rect {
    Rect::from_two_pos(clamp_img(a, w, h), clamp_img(b, w, h))
}

fn rect_round(r: Rect) -> Rect {
    Rect::from_min_max(
        pos2(r.min.x.round(), r.min.y.round()),
        pos2(r.max.x.round(), r.max.y.round()),
    )
}

fn update_drag(drag: &mut DragState, ip: Pos2) {
    match drag {
        DragState::Pen { points } => {
            if points.last().map(|l| l.distance(ip) > 0.7).unwrap_or(true) {
                points.push(ip);
            }
        }
        DragState::Arrow { to, .. }
        | DragState::Rect { to, .. }
        | DragState::Ellipse { to, .. }
        | DragState::Highlight { to, .. }
        | DragState::Blur { to, .. } => *to = ip,
    }
}

fn build_annotation(drag: DragState, ed: &EditorState) -> Option<Annotation> {
    match drag {
        DragState::Pen { points } => {
            if points.is_empty() {
                None
            } else {
                Some(Annotation::Pen {
                    points,
                    color: ed.color,
                    width: ed.stroke,
                })
            }
        }
        DragState::Arrow { from, to } => {
            if from.distance(to) < 5.0 {
                None
            } else {
                Some(Annotation::Arrow {
                    from,
                    to,
                    color: ed.color,
                    width: ed.stroke,
                })
            }
        }
        DragState::Rect { from, to } => {
            let rect = Rect::from_two_pos(from, to);
            if rect.width() < 4.0 || rect.height() < 4.0 {
                None
            } else {
                Some(Annotation::Rect {
                    rect,
                    color: ed.color,
                    width: ed.stroke,
                })
            }
        }
        DragState::Ellipse { from, to } => {
            let rect = Rect::from_two_pos(from, to);
            if rect.width() < 4.0 || rect.height() < 4.0 {
                None
            } else {
                Some(Annotation::Ellipse {
                    rect,
                    color: ed.color,
                    width: ed.stroke,
                })
            }
        }
        DragState::Highlight { from, to } => {
            let rect = Rect::from_two_pos(from, to);
            if rect.width() < 4.0 || rect.height() < 4.0 {
                None
            } else {
                Some(Annotation::Highlight {
                    rect,
                    color: ed.highlight_color,
                })
            }
        }
        DragState::Blur { from, to } => {
            let rect = Rect::from_two_pos(from, to);
            if rect.width() < 4.0 || rect.height() < 4.0 {
                None
            } else {
                Some(Annotation::Blur {
                    rect,
                    strength: ed.blur_strength,
                })
            }
        }
    }
}

fn draw_dashed_line(painter: &Painter, a: Pos2, b: Pos2, color: Color32, width: f32, dash: f32, gap: f32) {
    let delta = b - a;
    let len = delta.length();
    if len < 0.5 {
        return;
    }
    let dir = delta / len;
    let mut pos = 0.0;
    while pos < len {
        let end = (pos + dash).min(len);
        painter.line_segment([a + dir * pos, a + dir * end], Stroke::new(width, color));
        pos += dash + gap;
    }
}

fn draw_dashed_rect(painter: &Painter, rect: Rect, color: Color32, width: f32, dash: f32, gap: f32) {
    draw_dashed_line(painter, rect.left_top(), rect.right_top(), color, width, dash, gap);
    draw_dashed_line(painter, rect.right_top(), rect.right_bottom(), color, width, dash, gap);
    draw_dashed_line(painter, rect.right_bottom(), rect.left_bottom(), color, width, dash, gap);
    draw_dashed_line(painter, rect.left_bottom(), rect.left_top(), color, width, dash, gap);
}

fn draw_blur_preview(painter: &Painter, rect: Rect, strength: f32) {
    let r = rect.shrink(0.5);
    if r.width() < 2.0 || r.height() < 2.0 {
        return;
    }
    painter.rect_filled(r, 0, Color32::from_rgba_unmultiplied(128, 128, 132, 170));
    let cell = (strength * 0.55).clamp(4.0, 14.0);
    let cols = ((r.width() / cell).ceil() as i32).clamp(1, 120);
    let rows = ((r.height() / cell).ceil() as i32).clamp(1, 120);
    for row in 0..rows {
        for col in 0..cols {
            if (row + col) % 2 == 0 {
                let c = Rect::from_min_size(
                    pos2(r.left() + col as f32 * cell, r.top() + row as f32 * cell),
                    vec2(cell, cell),
                )
                .intersect(r);
                if c.width() > 0.5 && c.height() > 0.5 {
                    painter.rect_filled(c, 0, Color32::from_rgba_unmultiplied(200, 200, 205, 60));
                }
            }
        }
    }
    draw_dashed_rect(painter, r, Color32::from_rgba_unmultiplied(245, 245, 247, 230), 1.4, 5.0, 4.0);
}

fn draw_drag_preview(
    painter: &Painter,
    drag: &DragState,
    to_scr: &impl Fn(Pos2) -> Pos2,
    zoom: f32,
    ed: &EditorState,
) {
    match drag {
        DragState::Pen { points, .. } => {
            if points.len() >= 2 {
                let pts: Vec<Pos2> = points.iter().map(|p| to_scr(*p)).collect();
                painter.add(Shape::line(
                    pts,
                    Stroke::new((ed.stroke * zoom).max(1.4), ed.color),
                ));
            } else if let Some(p) = points.first() {
                painter.circle_filled(to_scr(*p), (ed.stroke * zoom * 0.5).max(1.0), ed.color);
            }
        }
        DragState::Arrow { from, to, .. } => {
            let a = to_scr(*from);
            let b = to_scr(*to);
            let delta = b - a;
            let len = delta.length();
            if len < 1.0 {
                return;
            }
            let dir = delta / len;
            let width = (ed.stroke * zoom).max(1.4);
            let head_len = (ed.stroke * 4.0).clamp(12.0, 48.0) * zoom;
            let head_len = head_len.min(len * 0.9).max(6.0);
            let head_w = head_len * 0.56;
            let base = b - dir * head_len;
            painter.line_segment([a, base + dir * (width * 0.2)], Stroke::new(width, ed.color));
            let perp = vec2(-dir.y, dir.x);
            painter.add(Shape::convex_polygon(
                vec![b, base + perp * head_w, base - perp * head_w],
                ed.color,
                Stroke::NONE,
            ));
        }
        DragState::Rect { from, to, .. } => {
            let r = Rect::from_two_pos(to_scr(*from), to_scr(*to));
            painter.rect_stroke(
                r,
                0,
                Stroke::new((ed.stroke * zoom).max(1.4), ed.color),
                StrokeKind::Inside,
            );
        }
        DragState::Ellipse { from, to, .. } => {
            let r = Rect::from_two_pos(to_scr(*from), to_scr(*to));
            let c = r.center();
            let n = 48;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU;
                    pos2(c.x + r.width() * 0.5 * a.cos(), c.y + r.height() * 0.5 * a.sin())
                })
                .collect();
            painter.add(Shape::line(
                pts,
                Stroke::new((ed.stroke * zoom).max(1.4), ed.color),
            ));
        }
        DragState::Highlight { from, to, .. } => {
            let r = Rect::from_two_pos(to_scr(*from), to_scr(*to));
            let c = ed.highlight_color;
            painter.rect_filled(r, 0, Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 76));
        }
        DragState::Blur { from, to, .. } => {
            let r = Rect::from_two_pos(to_scr(*from), to_scr(*to));
            draw_blur_preview(painter, r, ed.blur_strength * zoom);
        }
    }
}

fn show_canvas(
    ui: &mut Ui,
    ctx: &Context,
    pal: &Palette,
    ed: &mut EditorState,
    renderer: &mut TextRenderer,
    rect: Rect,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0, pal.canvas);

    // Subtle dot grid.
    let step = 26.0;
    let dot_col = pal.alpha(pal.text, if pal.is_dark { 13 } else { 17 });
    let mut gy = rect.top() + 13.0;
    while gy < rect.bottom() {
        let mut gx = rect.left() + 13.0;
        while gx < rect.right() {
            painter.circle_filled(pos2(gx, gy), 0.9, dot_col);
            gx += step;
        }
        gy += step;
    }

    let img_w = ed.doc.width() as f32;
    let img_h = ed.doc.height() as f32;
    let margin = 34.0_f32;
    let avail = rect.shrink(margin);
    let fit = (avail.width() / img_w).min(avail.height() / img_h).clamp(0.02, 1.0);

    // Floating chrome rects (so canvas interactions can ignore them).
    let zoom_rect = Rect::from_min_size(
        pos2(rect.left() + 14.0, rect.bottom() - 14.0 - 34.0),
        vec2(162.0, 34.0),
    );

    let canvas_id = ui.id().with("editor-canvas");
    let cursor_icon = match ed.tool {
        Tool::Select => CursorIcon::Default,
        Tool::Text => CursorIcon::Text,
        _ => CursorIcon::Crosshair,
    };
    let resp = ui
        .interact(rect, canvas_id, Sense::click_and_drag())
        .on_hover_cursor(cursor_icon);

    // Middle-button pan + wheel zoom.
    let over_zoom_bar = ctx
        .input(|i| i.pointer.hover_pos())
        .map(|p| zoom_rect.contains(p))
        .unwrap_or(false);
    if ui.input(|i| i.pointer.middle_down()) && resp.hovered() {
        ed.pan += ui.input(|i| i.pointer.delta());
    }
    if resp.hovered() && !over_zoom_bar {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1 {
            let old_zoom = fit * ed.zoom_factor;
            let factor = (scroll * 0.0022).exp();
            let new_zf = (ed.zoom_factor * factor).clamp(0.5, 6.0);
            let new_zoom = fit * new_zf;
            let pointer = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center());
            let old_center = rect.center() + ed.pan;
            let img_pt = (pointer - old_center) / old_zoom;
            let new_center = pointer - img_pt * new_zoom;
            ed.zoom_factor = new_zf;
            ed.pan = new_center - rect.center();
        }
    }
    if (ed.zoom_factor - 1.0).abs() < 0.015 {
        ed.zoom_factor = 1.0;
    }
    ed.zoom_factor = ed.zoom_factor.clamp(0.5, 6.0);
    let zoom = fit * ed.zoom_factor;
    let disp = vec2(img_w * zoom, img_h * zoom);
    if ed.zoom_factor == 1.0 {
        ed.pan = Vec2::ZERO;
    }
    let max_pan_x = ((disp.x - avail.width()) * 0.5 + 70.0).max(0.0);
    let max_pan_y = ((disp.y - avail.height()) * 0.5 + 70.0).max(0.0);
    ed.pan.x = ed.pan.x.clamp(-max_pan_x, max_pan_x);
    ed.pan.y = ed.pan.y.clamp(-max_pan_y, max_pan_y);
    let center = rect.center() + ed.pan;
    let image_rect = Rect::from_center_size(center, disp);

    let to_img = |p: Pos2| -> Pos2 {
        pos2(
            (p.x - image_rect.min.x) / zoom,
            (p.y - image_rect.min.y) / zoom,
        )
    };
    let to_scr = |p: Pos2| -> Pos2 {
        pos2(image_rect.min.x + p.x * zoom, image_rect.min.y + p.y * zoom)
    };

    // ---- Image ---------------------------------------------------------------
    painter.rect_filled(
        image_rect.expand(4.0).translate(vec2(0.0, 10.0)),
        6,
        Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 95 } else { 34 }),
    );
    if let Some(tex) = &ed.composed_tex {
        painter.image(
            tex.id(),
            image_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    painter.rect_stroke(
        image_rect,
        0,
        Stroke::new(1.0_f32, pal.border_strong),
        StrokeKind::Outside,
    );

    // ---- OCR boxes -----------------------------------------------------------
    if ed.show_boxes {
        if let Some(result) = &ed.ocr {
            let ink = if pal.is_dark {
                Color32::from_rgb(245, 245, 247)
            } else {
                Color32::from_rgb(12, 12, 14)
            };
            for (i, line) in result.lines.iter().enumerate().take(180) {
                let [x, y, w, h] = line.rect;
                if w <= 0.5 || h <= 0.5 {
                    continue;
                }
                let r = Rect::from_min_size(to_scr(pos2(x, y)), vec2(w * zoom, h * zoom));
                if !r.intersects(rect) || r.width() < 3.0 {
                    continue;
                }
                painter.rect_filled(
                    r,
                    2,
                    Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), 18),
                );
                painter.rect_stroke(
                    r,
                    2,
                    Stroke::new(
                        1.1_f32,
                        Color32::from_rgba_unmultiplied(ink.r(), ink.g(), ink.b(), 200),
                    ),
                    StrokeKind::Inside,
                );
                let tag = format!("{}", i + 1);
                let gal = painter.layout_no_wrap(tag, semibold(9.0), pal.inverse_text);
                let tw = gal.size().x + 8.0;
                let chip = Rect::from_min_size(
                    pos2(r.min.x + 1.0, (r.min.y - 15.0).max(rect.top() + 3.0)),
                    vec2(tw, 14.0),
                );
                painter.rect_filled(chip, 3, pal.alpha(pal.inverse_bg, 235));
                painter.galley(
                    pos2(chip.min.x + 4.0, chip.center().y - gal.size().y * 0.5),
                    gal,
                    pal.inverse_text,
                );
            }
        }
    }

    // ---- Selection outline ---------------------------------------------------
    if ed.tool == Tool::Select {
        if let Some(idx) = ed.selected {
            if let Some(a) = ed.doc.annotations.get(idx) {
                let b = a.bounds();
                let r = Rect::from_min_max(to_scr(b.min), to_scr(b.max)).expand(4.0);
                if r.is_finite() && r.width() < 20_000.0 {
                    draw_dashed_rect(&painter, r, pal.inverse_bg, 1.4, 5.0, 4.0);
                    for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
                        let hr = Rect::from_center_size(c, vec2(7.0, 7.0));
                        painter.rect_filled(hr, 2, pal.inverse_bg);
                        painter.rect_stroke(hr, 2, Stroke::new(1.0_f32, pal.bg), StrokeKind::Inside);
                    }
                }
            }
        }
    }

    // ---- Pointer interactions -------------------------------------------------
    let pointer_over_image = ctx
        .input(|i| i.pointer.hover_pos())
        .map(|p| image_rect.contains(p))
        .unwrap_or(false);
    if pointer_over_image {
        if let Some(p) = ctx.input(|i| i.pointer.hover_pos()) {
            ed.last_cursor_img = Some(clamp_img(to_img(p), img_w, img_h));
        }
    } else {
        ed.last_cursor_img = None;
    }

    if resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            if image_rect.contains(p) {
                let ip = clamp_img(to_img(p), img_w, img_h);
                match ed.tool {
                    Tool::Select => {
                        ed.selected = ed.doc.hit_test(ip);
                    }
                    Tool::Step => {
                        ed.steps += 1;
                        let number = ed.steps;
                        ed.doc.add(Annotation::Step {
                            pos: ip,
                            number,
                            color: ed.color,
                            size: ed.step_size,
                        });
                        ed.refresh_composed(ctx, renderer);
                        ed.ocr_block.invalidate();
                    }
                    Tool::Text => {
                        if ed.draft.is_some() {
                            ed.finish_draft(ctx, renderer, true);
                        }
                        let id = canvas_id.with("text-draft");
                        ed.draft = Some(TextDraft {
                            pos: ip,
                            input: ShapedInputState::new(),
                            id,
                            focus_requested: true,
                        });
                        ed.selected = None;
                    }
                    _ => {}
                }
            } else if ed.tool == Tool::Select {
                ed.selected = None;
            }
        }
    }

    if resp.drag_started() {
        let origin = ctx
            .input(|i| i.pointer.press_origin())
            .or_else(|| resp.interact_pointer_pos());
        if let Some(o) = origin {
            if image_rect.contains(o) {
                let ip = clamp_img(to_img(o), img_w, img_h);
                match ed.tool {
                    Tool::Pen => ed.drag = Some(DragState::Pen { points: vec![ip] }),
                    Tool::Arrow => ed.drag = Some(DragState::Arrow { from: ip, to: ip }),
                    Tool::Rect => ed.drag = Some(DragState::Rect { from: ip, to: ip }),
                    Tool::Ellipse => ed.drag = Some(DragState::Ellipse { from: ip, to: ip }),
                    Tool::Highlight => ed.drag = Some(DragState::Highlight { from: ip, to: ip }),
                    Tool::Blur => ed.drag = Some(DragState::Blur { from: ip, to: ip }),
                    Tool::Crop => {
                        ed.crop_start = Some(ip);
                        ed.crop_rect = None;
                    }
                    _ => {}
                }
            }
        }
    }

    if resp.dragged() {
        if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
            let ip = clamp_img(to_img(p), img_w, img_h);
            if ed.tool == Tool::Crop {
                if let Some(s) = ed.crop_start {
                    ed.crop_rect = Some(rect_round(norm_rect(s, ip, img_w, img_h)));
                }
            } else if let Some(drag) = &mut ed.drag {
                update_drag(drag, ip);
            }
        }
    }

    if resp.drag_stopped() {
        let last = ctx
            .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));
        let last_ip = last.map(|p| clamp_img(to_img(p), img_w, img_h));
        if ed.tool == Tool::Crop {
            if let Some(s) = ed.crop_start.take() {
                if let Some(ip) = last_ip {
                    let r = rect_round(norm_rect(s, ip, img_w, img_h));
                    if r.width() >= 4.0 && r.height() >= 4.0 {
                        ed.crop_rect = Some(r);
                    } else {
                        ed.crop_rect = None;
                    }
                }
            }
        } else if let Some(mut drag) = ed.drag.take() {
            if let (Some(ip), DragState::Pen { .. }) = (last_ip, &mut drag) {
                update_drag(&mut drag, ip);
            } else if let (Some(ip), _) = (last_ip, &drag) {
                if !matches!(drag, DragState::Pen { .. }) {
                    update_drag(&mut drag, ip);
                }
            }
            if let Some(annotation) = build_annotation(drag, ed) {
                ed.doc.add(annotation);
                ed.selected = None;
                ed.refresh_composed(ctx, renderer);
                ed.ocr_block.invalidate();
            }
        }
    }

    // Commit draft with Ctrl+Enter / cancel with Esc is handled inside the
    // inspector widget; nothing to do here.

    // ---- Crop overlay ----------------------------------------------------------
    if ed.tool == Tool::Crop {
        if let Some(crop) = ed.crop_rect {
            let scr = Rect::from_min_max(to_scr(crop.min), to_scr(crop.max)).intersect(image_rect);
            if scr.width() > 1.0 && scr.height() > 1.0 {
                let dim = Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 150 } else { 110 });
                painter.rect_filled(
                    Rect::from_min_max(image_rect.min, pos2(image_rect.max.x, scr.min.y)),
                    0,
                    dim,
                );
                painter.rect_filled(
                    Rect::from_min_max(pos2(image_rect.min.x, scr.max.y), image_rect.max),
                    0,
                    dim,
                );
                painter.rect_filled(
                    Rect::from_min_max(pos2(image_rect.min.x, scr.min.y), pos2(scr.min.x, scr.max.y)),
                    0,
                    dim,
                );
                painter.rect_filled(
                    Rect::from_min_max(pos2(scr.max.x, scr.min.y), pos2(image_rect.max.x, scr.max.y)),
                    0,
                    dim,
                );
                let grid = Color32::from_rgba_unmultiplied(255, 255, 255, 70);
                for i in 1..3 {
                    let fx = scr.left() + scr.width() * i as f32 / 3.0;
                    let fy = scr.top() + scr.height() * i as f32 / 3.0;
                    painter.line_segment([pos2(fx, scr.top()), pos2(fx, scr.bottom())], Stroke::new(1.0_f32, grid));
                    painter.line_segment([pos2(scr.left(), fy), pos2(scr.right(), fy)], Stroke::new(1.0_f32, grid));
                }
                painter.rect_stroke(scr, 0, Stroke::new(2.0_f32, Color32::WHITE), StrokeKind::Inside);
                painter.rect_stroke(scr.expand(1.0), 0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 160)), StrokeKind::Outside);
                for c in [scr.left_top(), scr.right_top(), scr.left_bottom(), scr.right_bottom()] {
                    let hr = Rect::from_center_size(c, vec2(9.0, 9.0));
                    painter.rect_filled(hr, 2, Color32::WHITE);
                    painter.rect_stroke(hr, 2, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0, 0, 0, 180)), StrokeKind::Inside);
                }
                let label = format!("{} × {}  px", crop.width().round() as i32, crop.height().round() as i32);
                let gal = painter.layout_no_wrap(label, semibold(12.0), pal.inverse_text);
                let bw = gal.size().x + 22.0;
                let bx = (scr.center().x - bw * 0.5).clamp(rect.left() + 8.0, rect.right() - bw - 8.0);
                let by = if scr.top() > rect.top() + 48.0 + 36.0 {
                    scr.top() - 36.0
                } else {
                    (scr.bottom() + 8.0).min(rect.bottom() - 78.0)
                };
                let badge = Rect::from_min_size(pos2(bx, by), vec2(bw, 28.0));
                painter.rect_filled(badge, CornerRadius::same(9), pal.inverse_bg);
                painter.galley(pos2(badge.center().x - gal.size().x * 0.5, badge.center().y - gal.size().y * 0.5), gal, pal.inverse_text);
            }
        }
    }

    // ---- Live drag preview -----------------------------------------------------
    if let Some(drag) = &ed.drag {
        draw_drag_preview(&painter, drag, &to_scr, zoom, ed);
    }

    // ---- Text draft marker ------------------------------------------------------
    if let Some(draft) = &ed.draft {
        let sp = to_scr(draft.pos);
        let sp = pos2(sp.x.clamp(rect.left() + 12.0, rect.right() - 12.0), sp.y.clamp(rect.top() + 48.0, rect.bottom() - 60.0));
        let col = pal.inverse_bg;
        painter.circle_stroke(sp, 9.0, Stroke::new(1.6_f32, col));
        painter.circle_filled(sp, 2.4, col);
        painter.line_segment([sp - vec2(16.0, 0.0), sp - vec2(11.0, 0.0)], Stroke::new(1.4_f32, col));
        painter.line_segment([sp + vec2(11.0, 0.0), sp + vec2(16.0, 0.0)], Stroke::new(1.4_f32, col));
        painter.line_segment([sp - vec2(0.0, 16.0), sp - vec2(0.0, 11.0)], Stroke::new(1.4_f32, col));
        painter.line_segment([sp + vec2(0.0, 11.0), sp + vec2(0.0, 16.0)], Stroke::new(1.4_f32, col));
        let gal = painter.layout_no_wrap("Type in the panel →".to_string(), semibold(11.0), pal.inverse_text);
        let tip = Rect::from_min_size(
            pos2((sp.x + 16.0).min(rect.right() - gal.size().x - 26.0), sp.y - 11.0),
            vec2(gal.size().x + 18.0, 22.0),
        );
        painter.rect_filled(tip, CornerRadius::same(8), pal.alpha(pal.inverse_bg, 240));
        painter.galley(pos2(tip.min.x + 9.0, tip.center().y - gal.size().y * 0.5), gal, pal.inverse_text);
    }

    // ---- Top-left hint pill ------------------------------------------------------
    let hint_text = format!("{}  ·  {}", ed.tool.name(), ed.tool.hint());
    let hint_gal = painter.layout_no_wrap(hint_text, semibold(11.5), pal.text_secondary);
    let hint_rect = Rect::from_min_size(pos2(rect.left() + 14.0, rect.top() + 14.0), vec2(hint_gal.size().x + 24.0, 28.0));
    painter.rect_filled(hint_rect, CornerRadius::same(14), pal.alpha(pal.panel, 238));
    painter.rect_stroke(hint_rect, CornerRadius::same(14), Stroke::new(1.0_f32, pal.border), StrokeKind::Inside);
    painter.galley(pos2(hint_rect.center().x - hint_gal.size().x * 0.5, hint_rect.center().y - hint_gal.size().y * 0.5), hint_gal, pal.text_secondary);

    // ---- Zoom controls -------------------------------------------------------------
    ui.painter().rect_filled(zoom_rect, CornerRadius::same(12), pal.alpha(pal.panel, 242));
    ui.painter().rect_stroke(zoom_rect, CornerRadius::same(12), Stroke::new(1.0_f32, pal.border), StrokeKind::Inside);
    let mut z_out = false;
    let mut z_in = false;
    let mut z_fit = false;
    let zoom_ui_rect = zoom_rect.shrink2(vec2(4.0, 2.0));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(zoom_ui_rect)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.set_clip_rect(zoom_rect);
            ui.spacing_mut().item_spacing = vec2(1.0, 0.0);
            if icon_button(ui, pal, Icon::ZoomOut, false, 28.0, "Zoom out (scroll)").clicked() {
                z_out = true;
            }
            let (r, _) = ui.allocate_exact_size(vec2(50.0, 28.0), Sense::hover());
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                format!("{:.0}%", zoom * 100.0),
                mono(11.5),
                pal.text,
            );
            if icon_button(ui, pal, Icon::ZoomIn, false, 28.0, "Zoom in (scroll)").clicked() {
                z_in = true;
            }
            ui.add_space(2.0);
            if icon_button(ui, pal, Icon::Fit, false, 28.0, "Fit to window").clicked() {
                z_fit = true;
            }
        },
    );
    if z_out {
        ed.zoom_factor = (ed.zoom_factor / 1.25).max(0.5);
        ctx.request_repaint();
    }
    if z_in {
        ed.zoom_factor = (ed.zoom_factor * 1.25).min(6.0);
        ctx.request_repaint();
    }
    if z_fit {
        ed.zoom_factor = 1.0;
        ed.pan = Vec2::ZERO;
        ctx.request_repaint();
    }

    // ---- Coordinates pill ------------------------------------------------------------
    let coords = match ed.last_cursor_img {
        Some(p) if pointer_over_image => format!(
            "x {}   y {}   ·   {} × {} px",
            p.x.round() as i32,
            p.y.round() as i32,
            ed.doc.width(),
            ed.doc.height()
        ),
        _ => format!("{} × {} px", ed.doc.width(), ed.doc.height()),
    };
    let cgal = painter.layout_no_wrap(coords, mono(11.0), pal.text_secondary);
    let (cw, ch) = (cgal.size().x + 24.0, 30.0);
    let cr = Rect::from_min_size(pos2(rect.right() - 14.0 - cw, rect.bottom() - 14.0 - ch), vec2(cw, ch));
    painter.rect_filled(cr, CornerRadius::same(11), pal.alpha(pal.panel, 238));
    painter.rect_stroke(cr, CornerRadius::same(11), Stroke::new(1.0_f32, pal.border), StrokeKind::Inside);
    painter.galley(pos2(cr.center().x - cgal.size().x * 0.5, cr.center().y - cgal.size().y * 0.5), cgal, pal.text_secondary);

    // ---- Toast ------------------------------------------------------------------------
    if let Some(toast) = &ed.toast {
        let age = toast.at.elapsed();
        if age > Duration::from_millis(2400) {
            ed.toast = None;
        } else {
            let remaining = Duration::from_millis(2400).saturating_sub(age);
            ctx.request_repaint_after(remaining.min(Duration::from_millis(200)));
            let font = semibold(12.5);
            let tgal = painter.layout_no_wrap(toast.text.clone(), font, pal.inverse_text);
            let tw = tgal.size().x + 48.0;
            let tr = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 70.0),
                vec2(tw, 36.0),
            );
            painter.rect_filled(tr.expand(3.0), CornerRadius::same(21), pal.alpha(pal.panel, 120));
            painter.rect_filled(tr, CornerRadius::same(18), pal.inverse_bg);
            let icon_rect = Rect::from_center_size(pos2(tr.left() + 20.0, tr.center().y), vec2(14.0, 14.0));
            paint_icon(
                &painter,
                icon_rect,
                if toast.error { Icon::Close } else { Icon::Check },
                if toast.error { pal.signal } else { pal.inverse_text },
                pal.inverse_bg,
            );
            painter.galley(
                pos2(tr.left() + 34.0, tr.center().y - tgal.size().y * 0.5),
                tgal,
                pal.inverse_text,
            );
        }
    }
}

fn show_inspector(
    ui: &mut Ui,
    ctx: &Context,
    pal: &Palette,
    ed: &mut EditorState,
    renderer: &mut TextRenderer,
    config: &Config,
    langs: &[OcrLanguage],
    clipboard: &mut ClipboardStore,
    rect: Rect,
) {
    let pad = 12.0;
    let inner = Rect::from_min_max(
        pos2(rect.left() + pad, rect.top() + 10.0),
        pos2(rect.right() - pad, rect.bottom() - 6.0),
    );
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::LEFT)),
        |ui| {
            ui.set_clip_rect(rect);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(inner.width());
                    show_tool_section(ui, ctx, pal, ed, renderer);
                    ui.add_space(10.0);
                    show_export_section(ui, ctx, pal, ed, renderer, config, clipboard);
                    ui.add_space(10.0);
                    show_ocr_section(ui, ctx, pal, ed, renderer, config, langs, clipboard);
                    ui.add_space(10.0);
                    show_details_section(ui, pal, ed);
                    ui.add_space(16.0);
                });
        },
    );
}

fn kv_row(ui: &mut Ui, pal: &Palette, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).font(regular(12.0)).color(pal.text_muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(value).font(mono(11.5)).color(pal.text_secondary));
        });
    });
}

fn slider_row(
    ui: &mut Ui,
    pal: &Palette,
    label: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    suffix: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.add_sized(
            [74.0, 22.0],
            egui::Label::new(
                RichText::new(label)
                    .font(semibold(11.5))
                    .color(pal.text_secondary),
            ),
        );
        let value_w = 42.0;
        let slider_w = (ui.available_width() - value_w - 6.0).max(50.0);
        ui.spacing_mut().slider_width = slider_w;
        let resp = ui.add(
            egui::Slider::new(value, range)
                .show_value(false)
                .trailing_fill(false),
        );
        changed = resp.changed();
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{:.0}{}", value.round(), suffix))
                    .font(mono(11.0))
                    .color(pal.text),
            );
        });
    });
    changed
}

fn toggle_row(ui: &mut Ui, pal: &Palette, label: &str, value: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(label)
                .font(semibold(11.5))
                .color(pal.text_secondary),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            changed = toggle(ui, pal, value);
        });
    });
    changed
}

fn swatch_row(ui: &mut Ui, pal: &Palette, colors: &[Color32], active: &mut Color32) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for &c in colors {
            let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let center = rect.center();
            let painter = ui.painter();
            if resp.hovered() {
                painter.circle_filled(center, 13.0, pal.hover);
            }
            let selected = *active == c;
            painter.circle_filled(center, 9.0, c);
            painter.circle_stroke(
                center,
                9.0,
                Stroke::new(
                    1.0_f32,
                    if c.r() > 220 && c.g() > 220 && c.b() > 220 {
                        Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 90 } else { 70 })
                    } else {
                        pal.alpha(pal.border_strong, 200)
                    },
                ),
            );
            if selected {
                painter.circle_stroke(center, 12.0, Stroke::new(1.6_f32, pal.text));
            }
            if resp.clicked() && !selected {
                *active = c;
                changed = true;
            }
        }
    });
    changed
}

fn info_note(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(RichText::new(text).font(regular(11.5)).color(pal.text_muted));
    });
}

fn show_tool_section(
    ui: &mut Ui,
    ctx: &Context,
    pal: &Palette,
    ed: &mut EditorState,
    renderer: &mut TextRenderer,
) {
    crate::theme::card_frame(pal, 14, 14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section_label(ui, pal, "Tool");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} ({})", ed.tool.name(), ed.tool.hotkey()))
                        .font(semibold(11.5))
                        .color(pal.text_secondary),
                );
            });
        });
        ui.add_space(6.0);

        if ed.tool == Tool::Text {
            let mut add_clicked = false;
            let mut cancel_clicked = false;
            let mut submitted = false;
            let mut cancelled = false;
            if ed.draft.is_some() {
                let avail = ui.available_width();
                ui.label(
                    RichText::new("Text to place")
                        .font(semibold(11.0))
                        .color(pal.text_muted),
                );
                ui.add_space(2.0);
                if let Some(draft) = ed.draft.as_mut() {
                    let mut opts = ShapedInputOpts::new(draft.id, pal, avail);
                    opts.min_height = 88.0;
                    opts.max_height = 170.0;
                    opts.multiline = true;
                    opts.font_size = 17.0;
                    opts.padding = vec2(10.0, 9.0);
                    opts.radius = 10;
                    opts.border_focus = pal.border_strong;
                    opts.placeholder = "Type in Arabic, English, or both…";
                    opts.request_focus = draft.focus_requested;
                    let resp = shaped_input(ui, renderer, &mut draft.input, opts);
                    draft.focus_requested = false;
                    let _ = resp;
                    submitted = draft.input.submitted;
                    cancelled = draft.input.cancelled;
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Ctrl+Enter adds · Esc cancels")
                        .font(regular(11.0))
                        .color(pal.text_muted),
                );
                ui.add_space(6.0);
                let w = (ui.available_width() - 8.0) * 0.5;
                ui.horizontal(|ui| {
                    if button(
                        ui,
                        pal,
                        "Add text",
                        Some(Icon::Check),
                        ButtonKind::Primary,
                        w,
                        34.0,
                    )
                    .clicked()
                    {
                        add_clicked = true;
                    }
                    if button(ui, pal, "Cancel", None, ButtonKind::Secondary, w, 34.0).clicked() {
                        cancel_clicked = true;
                    }
                });
                ui.add_space(4.0);
            } else {
                ui.label(
                    RichText::new("Click anywhere on the image to place a text box. Arabic and English are shaped automatically.")
                        .font(regular(12.0))
                        .color(pal.text_secondary),
                );
                ui.add_space(6.0);
            }
            if submit_or_cancel(ed, ctx, renderer, add_clicked || submitted, cancel_clicked || cancelled) {
                // Draft finished; options remain visible below.
            }
        }

        match ed.tool {
            Tool::Blur => {
                slider_row(ui, pal, "Block size", &mut ed.blur_strength, 4.0..=44.0, " px");
                ui.add_space(6.0);
                info_note(ui, pal, "Drag over passwords, names or anything private. The area is pixelated in the final image.");
            }
            Tool::Crop => {
                if let Some(crop) = ed.crop_rect {
                    let w = crop.width().round().max(1.0) as u32;
                    let h = crop.height().round().max(1.0) as u32;
                    ui.label(
                        RichText::new(format!("Selection  ·  {} × {} px", w, h))
                            .font(semibold(12.5))
                            .color(pal.text),
                    );
                    ui.add_space(6.0);
                    let bw = ui.available_width();
                    if button(ui, pal, "Apply crop", Some(Icon::Crop), ButtonKind::Primary, bw, 36.0).clicked() {
                        ed.apply_crop(ctx, renderer);
                    }
                    ui.add_space(2.0);
                    if button(ui, pal, "Cancel", None, ButtonKind::Secondary, bw, 34.0).clicked() {
                        ed.crop_rect = None;
                        ed.crop_start = None;
                    }
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Enter applies · Esc cancels")
                            .font(regular(11.0))
                            .color(pal.text_muted),
                    );
                } else {
                    ui.label(
                        RichText::new("Drag a rectangle over the image to choose the area to keep, then press Enter.")
                            .font(regular(12.0))
                            .color(pal.text_secondary),
                    );
                }
            }
            Tool::Select => {
                if let Some(idx) = ed.selected {
                    if let Some(a) = ed.doc.annotations.get(idx) {
                        ui.label(
                            RichText::new(format!("Selected  ·  {}", a.kind_name()))
                                .font(semibold(12.5))
                                .color(pal.text),
                        );
                        let mut active = a.color().unwrap_or(ed.color);
                        let before = active;
                        if swatch_row(ui, pal, &EDITOR_SWATCHES, &mut active) {
                            let _ = before;
                            let target = if a.kind_name() == "Highlight" { &mut ed.highlight_color } else { &mut ed.color };
                            *target = active;
                            ed.doc.push_undo();
                            ed.doc.annotations[idx].set_color(active);
                            ed.refresh_composed(ctx, renderer);
                            ed.ocr_block.invalidate();
                            ed.set_toast("Color updated", false);
                        }
                        ui.add_space(6.0);
                        let bw = ui.available_width();
                        if button(ui, pal, "Delete annotation", Some(Icon::Trash), ButtonKind::Secondary, bw, 34.0).clicked() {
                            ed.selected = None;
                            ed.doc.remove(idx);
                            ed.refresh_composed(ctx, renderer);
                            ed.ocr_block.invalidate();
                            ed.set_toast("Annotation removed", false);
                        }
                    }
                } else {
                    ui.label(
                        RichText::new("Click an annotation to select it. Delete removes it. Scroll to zoom, middle-drag to pan.")
                            .font(regular(12.0))
                            .color(pal.text_secondary),
                    );
                }
            }
            Tool::Highlight => {
                ui.label(
                    RichText::new("Marker color")
                        .font(semibold(11.0))
                        .color(pal.text_muted),
                );
                ui.add_space(2.0);
                let mut active = ed.highlight_color;
                if swatch_row(ui, pal, &HIGHLIGHT_SWATCHES, &mut active) {
                    ed.highlight_color = active;
                }
            }
            _ => {
                ui.label(
                    RichText::new("Color")
                        .font(semibold(11.0))
                        .color(pal.text_muted),
                );
                ui.add_space(2.0);
                let mut active = ed.color;
                if swatch_row(ui, pal, &COLOR_SWATCHES, &mut active) {
                    ed.color = active;
                }
                ui.add_space(6.0);
                match ed.tool {
                    Tool::Pen | Tool::Arrow | Tool::Rect | Tool::Ellipse => {
                        slider_row(ui, pal, "Stroke", &mut ed.stroke, 1.0..=16.0, " px");
                    }
                    Tool::Text => {
                        slider_row(ui, pal, "Font size", &mut ed.font_size, 14.0..=96.0, " px");
                        ui.add_space(2.0);
                        toggle_row(ui, pal, "Text background", &mut ed.text_bg);
                    }
                    Tool::Step => {
                        slider_row(ui, pal, "Badge size", &mut ed.step_size, 20.0..=64.0, " px");
                        ui.add_space(4.0);
                        info_note(ui, pal, "Each click adds the next number automatically.");
                    }
                    _ => {}
                }
            }
        }
    });
}

/// Combined swatches used when recoloring an existing annotation. The first
/// three match both the editor and highlighter palettes; the signal red closes
/// the set so any annotation can be switched to it.
const EDITOR_SWATCHES: [Color32; 4] = [
    Color32::from_rgb(245, 245, 247),
    Color32::from_rgb(250, 204, 21),
    Color32::from_rgb(26, 26, 30),
    Color32::from_rgb(255, 69, 58),
];

fn submit_or_cancel(
    ed: &mut EditorState,
    ctx: &Context,
    renderer: &mut TextRenderer,
    submit: bool,
    cancel: bool,
) -> bool {
    if submit {
        ed.finish_draft(ctx, renderer, true);
        true
    } else if cancel {
        ed.finish_draft(ctx, renderer, false);
        true
    } else {
        false
    }
}

fn show_export_section(
    ui: &mut Ui,
    _ctx: &Context,
    pal: &Palette,
    ed: &mut EditorState,
    renderer: &mut TextRenderer,
    config: &Config,
    clipboard: &mut ClipboardStore,
) {
    crate::theme::card_frame(pal, 14, 14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_label(ui, pal, "Export");
        ui.add_space(6.0);
        let bw = ui.available_width();
        if button(ui, pal, "Copy image", Some(Icon::Copy), ButtonKind::Primary, bw, 36.0).clicked() {
            let (w, h) = (ed.composed_img.width(), ed.composed_img.height());
            if clipboard.copy_image(ed.composed_img.as_raw(), w, h) {
                ed.set_toast("Image copied to clipboard", false);
            } else {
                ed.set_toast("Could not access the clipboard", true);
            }
        }
        ui.add_space(4.0);
        let half = (ui.available_width() - 8.0) * 0.5;
        ui.horizontal(|ui| {
            if button(ui, pal, "Save PNG", Some(Icon::Save), ButtonKind::Secondary, half, 34.0)
                .on_hover_text("Ctrl+S")
                .clicked()
            {
                match ed.save_to(config.save_dir_path(), renderer, None) {
                    Ok(path) => ed.set_toast(format!("Saved  ·  {}", short_path(&path)), false),
                    Err(e) => ed.set_toast(format!("Save failed: {}", e), true),
                }
            }
            if button(ui, pal, "Save as…", None, ButtonKind::Secondary, half, 34.0)
                .on_hover_text("Choose a file name and folder (Ctrl+Shift+E)")
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("PNG image", &["png"])
                    .set_file_name(timestamp_name())
                    .set_directory(config.save_dir_path())
                    .save_file()
                {
                    let path = if path.extension().is_none() {
                        path.with_extension("png")
                    } else {
                        path
                    };
                    match ed.save_to(config.save_dir_path(), renderer, Some(path)) {
                        Ok(p) => ed.set_toast(format!("Saved  ·  {}", short_path(&p)), false),
                        Err(e) => ed.set_toast(format!("Save failed: {}", e), true),
                    }
                }
            }
        });
        ui.add_space(4.0);
        info_note(ui, pal, &format!("Saves to {}", short_path(&config.save_dir_path())));
    });
}

fn paint_spinner(ui: &mut Ui, pal: &Palette, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    let center = rect.center();
    let radius = size * 0.36;
    let n = 18;
    let start = t * 4.2;
    for i in 0..n {
        let a0 = start + i as f32 / n as f32 * std::f32::consts::TAU;
        let a1 = a0 + 0.16;
        let alpha = (40.0 + (i as f32 / n as f32) * 200.0) as u8;
        let col = Color32::from_rgba_unmultiplied(pal.text.r(), pal.text.g(), pal.text.b(), alpha);
        let p0 = center + vec2(a0.cos(), a0.sin()) * radius;
        let p1 = center + vec2(a1.cos(), a1.sin()) * radius;
        ui.painter().line_segment([p0, p1], Stroke::new(1.8_f32, col));
    }
    ui.ctx().request_repaint_after(Duration::from_millis(50));
}

fn show_ocr_section(
    ui: &mut Ui,
    ctx: &Context,
    pal: &Palette,
    ed: &mut EditorState,
    renderer: &mut TextRenderer,
    config: &Config,
    langs: &[OcrLanguage],
    clipboard: &mut ClipboardStore,
) {
    let mut start_ocr = false;
    if ed.pending_lang_scan && !ed.ocr_running {
        ed.pending_lang_scan = false;
        start_ocr = true;
    }
    crate::theme::card_frame(pal, 14, 14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section_label(ui, pal, "Text recognition");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ed.ocr_running {
                    ui.label(
                        RichText::new("Recognizing…")
                            .font(semibold(11.0))
                            .color(pal.text_secondary),
                    );
                } else if let Some(res) = &ed.ocr {
                    ui.label(
                        RichText::new(format!("{} ms", res.elapsed_ms))
                            .font(mono(11.0))
                            .color(pal.text_secondary),
                    );
                }
            });
        });
        ui.add_space(6.0);

        // ---- Language chip (cycles Auto → each installed language) ----------
        let auto_tag = ocr::pick_auto(langs);
        let effective_tag = ed
            .ocr_lang
            .clone()
            .or_else(|| {
                ed.ocr
                    .as_ref()
                    .map(|r| r.language.clone())
                    .filter(|t| !t.is_empty() && langs.iter().any(|l| l.tag.eq_ignore_ascii_case(t)))
            })
            .or(auto_tag);
        let effective_name = effective_tag
            .as_ref()
            .and_then(|t| {
                langs
                    .iter()
                    .find(|l| l.tag.eq_ignore_ascii_case(t))
                    .map(|l| l.name.clone())
            })
            .unwrap_or_else(|| "Windows default".to_string());
        let is_auto = ed.ocr_lang.is_none();
        if !langs.is_empty() {
            let chip_label = if is_auto {
                format!("Auto · {}", effective_name)
            } else {
                effective_name.clone()
            };
            let lines_label = ed
                .ocr
                .as_ref()
                .filter(|_| !ed.ocr_running)
                .map(|res| {
                    format!(
                        "{} {}",
                        res.lines.len(),
                        if res.lines.len() == 1 { "line" } else { "lines" }
                    )
                });
            ui.horizontal(|ui| {
                if lang_chip(ui, pal, &chip_label, is_auto, ed.ocr_running) {
                    let next = match &ed.ocr_lang {
                        None => Some(langs[0].tag.clone()),
                        Some(cur) => {
                            let idx = langs
                                .iter()
                                .position(|l| l.tag.eq_ignore_ascii_case(cur));
                            match idx {
                                Some(i) if i + 1 < langs.len() => Some(langs[i + 1].tag.clone()),
                                _ => None,
                            }
                        }
                    };
                    ed.ocr_lang = next;
                    ed.auto_copied_ocr = false;
                    if ed.ocr_running {
                        ed.pending_lang_scan = true;
                    } else {
                        start_ocr = true;
                    }
                }
                if let Some(label) = lines_label {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(label)
                                .font(regular(11.2))
                                .color(pal.text_muted),
                        );
                    });
                }
            });
            ui.add_space(6.0);
        }

        if ed.ocr_running {
            ui.horizontal(|ui| {
                paint_spinner(ui, pal, 18.0);
                ui.label(
                    RichText::new("Reading text on this PC…")
                        .font(regular(12.0))
                        .color(pal.text_secondary),
                );
            });
            let prev = ed.ocr.as_ref().map(|r| text_preview_for_display(&r.text, 1600));
            if let Some(text) = prev {
                // Keep the previous result visible while a re-scan runs.
                ui.add_space(6.0);
                ocr_text_box(ui, ctx, pal, ed, renderer, &text);
            }
        } else if let Some(err) = &ed.ocr_error {
            ui.label(
                RichText::new("Text recognition is not available yet.")
                    .font(semibold(12.0))
                    .color(pal.text),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(err)
                    .font(regular(11.5))
                    .color(pal.signal),
            );
            ui.add_space(4.0);
            info_note(ui, pal, "Install OCR languages in Windows Settings › Time & Language › Language & region, then scan again.");
            ui.add_space(6.0);
            let bw = ui.available_width();
            if button(ui, pal, "Try again", None, ButtonKind::Secondary, bw, 34.0).clicked() {
                start_ocr = true;
            }
        } else if let Some(res) = ed.ocr.clone() {
            let preview = text_preview_for_display(&res.text, 1800);
            if preview.trim().is_empty() {
                ui.label(
                    RichText::new("No readable text was found in this image.")
                        .font(regular(12.0))
                        .color(pal.text_secondary),
                );
            } else {
                ocr_text_box(ui, ctx, pal, ed, renderer, &preview);
            }
            if ed.ocr_stale {
                ui.add_space(4.0);
                ui.label(
                    RichText::new("The image changed since this scan.")
                        .font(regular(11.0))
                        .color(pal.text_muted),
                );
            }
            ui.add_space(6.0);
            let has_text = !res.text.trim().is_empty();
            let bw = ui.available_width();
            let left_w = if has_text { (bw - 8.0) * 0.56 } else { bw };
            ui.horizontal(|ui| {
                if button(ui, pal, "Copy text", Some(Icon::Copy), ButtonKind::Primary, left_w, 34.0).clicked() {
                    if let Some(res) = &ed.ocr {
                        let text = res.text.clone();
                        if clipboard.copy_text(&text) {
                            ed.set_toast("Text copied to clipboard", false);
                        } else {
                            ed.set_toast("Could not access the clipboard", true);
                        }
                    }
                }
                if has_text {
                    let right_w = (bw - 8.0) * 0.44;
                    if button(ui, pal, "Scan again", None, ButtonKind::Secondary, right_w, 34.0)
                        .on_hover_text("Run OCR again on the current image")
                        .clicked()
                    {
                        start_ocr = true;
                    }
                }
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Show text boxes")
                        .font(semibold(11.5))
                        .color(pal.text_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    toggle(ui, pal, &mut ed.show_boxes);
                });
            });
        } else {
            ui.label(
                RichText::new("Pull selectable text out of any screenshot, in every language Windows knows.")
                    .font(regular(12.0))
                    .color(pal.text_secondary),
            );
            ui.add_space(6.0);
            let bw = ui.available_width();
            if button(ui, pal, "Extract text", Some(Icon::Ocr), ButtonKind::Secondary, bw, 34.0).clicked() {
                start_ocr = true;
            }
        }
    });

    if start_ocr {
        ed.auto_copied_ocr = false;
        ed.start_ocr(renderer, config, langs);
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (r, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
        paint_icon(ui.painter(), r, Icon::Lock, pal.text_muted, pal.panel);
        ui.label(
            RichText::new("Runs on this PC with Windows OCR. Nothing is uploaded.")
                .font(regular(11.0))
                .color(pal.text_muted),
        );
    });
}

/// Compact chip that shows (and cycles) the OCR language.
fn lang_chip(ui: &mut Ui, pal: &Palette, label: &str, auto: bool, running: bool) -> bool {
    let max_w = ui.available_width();
    let font = semibold(11.5);
    let gal = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), pal.text);
    let natural = 14.0 + 14.0 + 5.0 + gal.size().x + 18.0 + 10.0;
    let w = natural.min(max_w).max(96.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let fill = if hovered { pal.hover } else { pal.panel_soft };
    let border = if hovered { pal.border_strong } else { pal.border };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(9), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );
    let ic = Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), vec2(13.0, 13.0));
    paint_icon(
        p,
        ic,
        Icon::Ocr,
        if auto { pal.text_secondary } else { pal.text },
        fill,
    );
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 29.0, rect.top()),
        pos2(rect.right() - 20.0, rect.bottom()),
    );
    p.with_clip_rect(text_rect).galley(
        pos2(rect.left() + 29.0, rect.center().y - gal.size().y * 0.5),
        gal,
        pal.text,
    );
    let cx = rect.right() - 13.0;
    let cy = rect.center().y;
    let col = if running { pal.text_muted } else { pal.text_secondary };
    p.line_segment(
        [pos2(cx - 4.0, cy - 2.0), pos2(cx, cy + 2.0)],
        Stroke::new(1.5_f32, col),
    );
    p.line_segment(
        [pos2(cx, cy + 2.0), pos2(cx + 4.0, cy - 2.0)],
        Stroke::new(1.5_f32, col),
    );
    let clicked = resp.clicked();
    if resp.hovered() {
        let _ = resp.on_hover_text("Click to cycle the OCR language for this image");
    }
    clicked
}

fn ocr_text_box(
    ui: &mut Ui,
    ctx: &Context,
    pal: &Palette,
    ed: &mut EditorState,
    renderer: &mut TextRenderer,
    text: &str,
) {
    egui::Frame::new()
        .fill(pal.panel_soft)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let max_w = ui.available_width();
            egui::ScrollArea::vertical()
                .max_height(150.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let _ = show_shaped_block(
                        ui,
                        ctx,
                        renderer,
                        &mut ed.ocr_block,
                        ui.id().with("ocr-block"),
                        text,
                        13.0,
                        pal.text,
                        max_w,
                    );
                });
        });
}

fn show_details_section(ui: &mut Ui, pal: &Palette, ed: &mut EditorState) {
    crate::theme::card_frame(pal, 14, 14).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section_label(ui, pal, "Details");
        ui.add_space(6.0);
        kv_row(ui, pal, "Image", &format!("{} × {} px", ed.doc.width(), ed.doc.height()));
        kv_row(ui, pal, "Annotations", &ed.doc.annotations.len().to_string());
        kv_row(ui, pal, "Changes", if ed.doc.modified { "Unsaved" } else { "None" });
    });
}
