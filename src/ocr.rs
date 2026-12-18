//! On-device OCR through Windows.Media.Ocr.
//!
//! No models are downloaded and no pixels leave the machine. The engine that
//! ships with Windows is used, so every language pack installed in Windows
//! (Arabic, English, Japanese, ...) becomes available automatically.

use anyhow::{anyhow, Context, Result};
use crossbeam_channel::Sender;
use std::io::Cursor;
use std::time::Instant;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

#[derive(Debug, Clone)]
pub struct OcrLanguage {
    pub tag: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct OcrLine {
    pub text: String,
    /// x, y, width, height in source-image pixels.
    pub rect: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct OcrResult {
    pub text: String,
    pub lines: Vec<OcrLine>,
    pub language: String,
    pub elapsed_ms: u128,
}

fn ensure_winrt() {
    unsafe {
        // RPC_E_CHANGED_MODE means the thread is already initialized with a
        // different apartment model; WinRT still works, so the error is ignored.
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
}

pub fn available_languages() -> Vec<OcrLanguage> {
    ensure_winrt();
    let mut out = Vec::new();
    if let Ok(list) = OcrEngine::AvailableRecognizerLanguages() {
        if let Ok(size) = list.Size() {
            for i in 0..size {
                if let Ok(lang) = list.GetAt(i) {
                    let tag = lang
                        .LanguageTag()
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    let name = lang
                        .DisplayName()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|_| tag.clone());
                    if !tag.is_empty() {
                        out.push(OcrLanguage { tag, name });
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// Pick a sensible default when the user has not chosen a language.
pub fn pick_auto(languages: &[OcrLanguage]) -> Option<String> {
    let find = |prefix: &str| {
        languages
            .iter()
            .find(|l| l.tag.to_lowercase().starts_with(prefix))
            .map(|l| l.tag.clone())
    };
    find("ar")
        .or_else(|| find("en"))
        .or_else(|| languages.first().map(|l| l.tag.clone()))
}

pub fn recognize(image: &image::RgbaImage, language_tag: Option<&str>) -> Result<OcrResult> {
    ensure_winrt();
    let started = Instant::now();
    let (w, h) = (image.width(), image.height());
    if w == 0 || h == 0 {
        return Err(anyhow!("The image is empty."));
    }

    // BMP encoding is uncompressed and takes a couple of milliseconds; PNG
    // would add tens of milliseconds of compression for no benefit here.
    let mut bmp = Vec::with_capacity((w * h * 4) as usize + 64);
    image
        .write_to(&mut Cursor::new(&mut bmp), image::ImageFormat::Bmp)
        .context("Could not encode image for OCR")?;

    let (text, lines, used_tag) = unsafe { winrt_recognize(&bmp, language_tag)? };
    Ok(OcrResult {
        text,
        lines,
        language: used_tag,
        elapsed_ms: started.elapsed().as_millis(),
    })
}

pub fn spawn_recognize(
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    language_tag: Option<String>,
    tx: Sender<Result<OcrResult>>,
) {
    std::thread::spawn(move || {
        let result = (|| -> Result<OcrResult> {
            let image = image::RgbaImage::from_raw(width, height, rgba)
                .ok_or_else(|| anyhow!("Invalid image buffer"))?;
            recognize(&image, language_tag.as_deref())
        })();
        let _ = tx.send(result);
        unsafe { RoUninitialize() };
    });
}

/// Auto mode: run every installed recognizer in parallel and keep the text
/// that looks most like real language. Recognition takes a few hundred
/// milliseconds, so the wall-clock cost is roughly that of the slowest
/// language rather than the sum of all of them.
pub fn spawn_recognize_auto(
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    candidates: Vec<String>,
    tx: Sender<Result<OcrResult>>,
) {
    std::thread::spawn(move || {
        let result = (|| -> Result<OcrResult> {
            let image = std::sync::Arc::new(
                image::RgbaImage::from_raw(width, height, rgba)
                    .ok_or_else(|| anyhow!("Invalid image buffer"))?,
            );
            if candidates.len() <= 1 {
                return recognize(&image, candidates.first().map(|s| s.as_str()));
            }
            let (rtx, rrx) = crossbeam_channel::unbounded::<Result<OcrResult>>();
            let mut handles = Vec::new();
            for tag in candidates {
                let image = image.clone();
                let rtx = rtx.clone();
                if let Ok(handle) = std::thread::Builder::new()
                    .name("lastsnap-ocr-lang".into())
                    .spawn(move || {
                        let r = recognize(&image, Some(&tag));
                        let _ = rtx.send(r);
                        unsafe { RoUninitialize() };
                    })
                {
                    handles.push(handle);
                }
            }
            drop(rtx);
            let mut best: Option<OcrResult> = None;
            let mut best_score = f64::NEG_INFINITY;
            let mut last_err = None;
            for r in rrx.iter() {
                match r {
                    Ok(res) => {
                        let score = score_text(&res.text, &res.language);
                        if score > best_score {
                            best_score = score;
                            best = Some(res);
                        }
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            for handle in handles {
                let _ = handle.join();
            }
            best.ok_or_else(|| {
                last_err.unwrap_or_else(|| anyhow!("No OCR language is available."))
            })
        })();
        let _ = tx.send(result);
        unsafe { RoUninitialize() };
    });
}

/// Rough "does this look like the script the recognizer expects" score.
/// Letters and digits add weight; characters of the recognizer's own script
/// add a little more; stray symbols subtract.
fn score_text(text: &str, tag: &str) -> f64 {
    let lower = tag.to_lowercase();
    let rtl = lower.starts_with("ar") || lower.starts_with("fa") || lower.starts_with("ur");
    let mut score = 0.0_f64;
    for c in text.chars() {
        let arabic = ('\u{0600}'..='\u{06FF}').contains(&c);
        let latin = c.is_ascii_alphabetic();
        if c.is_alphabetic() {
            score += 1.0;
            if rtl {
                if arabic {
                    score += 0.6;
                } else if latin {
                    score -= 0.1;
                }
            } else if latin {
                score += 0.3;
            } else if arabic {
                score -= 0.2;
            }
        } else if c.is_numeric() {
            score += 1.0;
        } else if c.is_whitespace()
            || ".,;:!?-_/\\()[]{}'\"`+%$#@&*…·،؛؟«»".contains(c)
        {
            // Punctuation is neutral.
        } else {
            score -= 0.8;
        }
    }
    score
}

unsafe fn winrt_recognize(
    bmp: &[u8],
    language_tag: Option<&str>,
) -> Result<(String, Vec<OcrLine>, String)> {
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bmp)?;
    let _ = writer.StoreAsync()?.get()?;
    let _ = writer.FlushAsync()?.get()?;
    let _ = writer.DetachStream()?;
    stream.Seek(0)?;

    let decoder = BitmapDecoder::CreateAsync(&stream)?.get()?;
    let bitmap = decoder.GetSoftwareBitmapAsync()?.get()?;

    let engine = create_engine(language_tag)?;
    let used_tag = engine
        .RecognizerLanguage()
        .ok()
        .and_then(|l| l.LanguageTag().ok())
        .map(|s| s.to_string())
        .unwrap_or_default();

    let result = engine.RecognizeAsync(&bitmap)?.get()?;
    let text = result.Text()?.to_string();
    let mut lines = Vec::new();
    let lines_view = result.Lines()?;
    let line_count = lines_view.Size()?;
    for i in 0..line_count {
        let line = lines_view.GetAt(i)?;
        let line_text = line.Text()?.to_string();
        let words = line.Words()?;
        let word_count = words.Size()?;
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for j in 0..word_count {
            if let Ok(word) = words.GetAt(j) {
                if let Ok(rect) = word.BoundingRect() {
                    min_x = min_x.min(rect.X);
                    min_y = min_y.min(rect.Y);
                    max_x = max_x.max(rect.X + rect.Width);
                    max_y = max_y.max(rect.Y + rect.Height);
                }
            }
        }
        if !line_text.trim().is_empty() {
            let rect = if min_x.is_finite() {
                [min_x, min_y, max_x - min_x, max_y - min_y]
            } else {
                [0.0, 0.0, 0.0, 0.0]
            };
            lines.push(OcrLine {
                text: line_text,
                rect,
            });
        }
    }
    Ok((text, lines, used_tag))
}

unsafe fn create_engine(language_tag: Option<&str>) -> Result<OcrEngine> {
    let try_tag = |tag: &str| -> Result<OcrEngine> {
        let language = Language::CreateLanguage(&HSTRING::from(tag))?;
        OcrEngine::TryCreateFromLanguage(&language).map_err(|e| anyhow!(e.to_string()))
    };

    if let Some(tag) = language_tag {
        if let Ok(engine) = try_tag(tag) {
            return Ok(engine);
        }
    }

    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }

    let list = OcrEngine::AvailableRecognizerLanguages()?;
    for i in 0..list.Size()? {
        let lang = list.GetAt(i)?;
        if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
            return Ok(engine);
        }
    }

    // Last resort: ask Windows for a language object directly.
    for tag in ["ar-SA", "en-US"] {
        if let Ok(engine) = try_tag(tag) {
            return Ok(engine);
        }
    }

    Err(anyhow!(
        "No Windows OCR language is installed. Add one in Settings > Time & Language > Language."
    ))
}
