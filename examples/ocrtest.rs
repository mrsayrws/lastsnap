use image::imageops::FilterType;
use image::RgbaImage;

fn main() {
    let path = std::env::args().nth(1).expect("usage: ocrtest <image>");
    let img = image::open(&path).expect("open").to_rgba8();
    for (label, scale) in [("1x", 1.0_f32), ("2x", 2.0_f32)] {
        let im: RgbaImage = if scale == 1.0 {
            img.clone()
        } else {
            image::imageops::resize(
                &img,
                (img.width() as f32 * scale) as u32,
                (img.height() as f32 * scale) as u32,
                FilterType::CatmullRom,
            )
        };
        for tag in ["en-US", "ar-SA"] {
            match lastsnap::ocr::recognize(&im, Some(tag)) {
                Ok(r) => {
                    println!("--- {} {} ({} ms) ---", label, tag, r.elapsed_ms);
                    println!("{}", r.text);
                }
                Err(e) => println!("--- {} {} ERR {}", label, tag, e),
            }
        }
    }
}
