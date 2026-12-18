//! Generates `assets/icon.ico` (and a 512px `assets/icon.png`) from the same
//! hand-drawn LastSnap mark that the running app uses for its window/tray.

fn bmp_entry(size: u32, rgba: &[u8]) -> Vec<u8> {
    let w = size as usize;
    let h = size as usize;
    let mut out = Vec::new();
    // BITMAPINFOHEADER
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&((h as i32) * 2).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&((w * h * 4) as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    // XOR bitmap, bottom-up BGRA.
    for y in (0..h).rev() {
        for x in 0..w {
            let i = (y * w + x) * 4;
            out.push(rgba[i + 2]);
            out.push(rgba[i + 1]);
            out.push(rgba[i]);
            out.push(rgba[i + 3]);
        }
    }
    // AND mask, rows padded to 32 bits.
    let stride = (w + 31) / 32 * 4;
    for y in (0..h).rev() {
        let mut row = vec![0u8; stride];
        for x in 0..w {
            if rgba[(y * w + x) * 4 + 3] < 16 {
                row[x / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend_from_slice(&row);
    }
    out
}

fn png_entry(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(rgba).expect("png data");
    }
    out
}

fn main() {
    let out_ico = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "assets/icon.ico".to_string());
    let out_png = std::env::args()
        .nth(2)
        .unwrap_or_else(|| "assets/icon.png".to_string());
    if let Some(parent) = std::path::Path::new(&out_ico).parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let sizes: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let images: Vec<(u32, Vec<u8>)> = sizes
        .iter()
        .map(|&s| {
            let rgba = lastsnap::platform::app_icon_rgba(s);
            let data = if s >= 256 {
                png_entry(s, &rgba)
            } else {
                bmp_entry(s, &rgba)
            };
            (s, data)
        })
        .collect();

    let mut ico = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (s, data) in &images {
        ico.push(if *s >= 256 { 0 } else { *s as u8 });
        ico.push(if *s >= 256 { 0 } else { *s as u8 });
        ico.push(0);
        ico.push(0);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
        ico.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += data.len();
    }
    for (_, data) in &images {
        ico.extend_from_slice(data);
    }
    std::fs::write(&out_ico, &ico).expect("write ico");

    let big = lastsnap::platform::app_icon_rgba(512);
    std::fs::write(&out_png, png_entry(512, &big)).expect("write png");
    println!("wrote {} ({} bytes) and {}", out_ico, ico.len(), out_png);
}
