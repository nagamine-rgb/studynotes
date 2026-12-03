//! 貼った画像を、ノートに十分な大きさまで縮めて保存する（同期の容量と時間を節約するため）。
//! - 長い辺が 2000px を超えるか、ファイルが 1.5MB を超える画像だけ縮める
//! - 透明部分がなければ JPEG（画質85）、あれば PNG
//! - GIF（アニメーション）・SVG はそのまま。縮めても小さくならなければ元のまま
//! - スマホ写真の向き（EXIF）を反映してから縮める。撮影場所などの EXIF 情報は付けない
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::io::Cursor;

pub const MAX_SIDE: u32 = 2000;
pub const MAX_BYTES: usize = 1_500_000;
const JPEG_QUALITY: u8 = 85;

/// 縮めた結果。ext は "jpg" などに変わることがある
pub struct Shrunk {
    pub data: Vec<u8>,
    pub ext: String,
}

fn has_transparency(img: &DynamicImage) -> bool {
    if !img.color().has_alpha() {
        return false;
    }
    img.to_rgba8().pixels().any(|p| p.0[3] < 255)
}

/// 縮める必要があれば縮める。対象外・失敗・小さくならないときは None（元のまま保存する）
pub fn shrink(data: &[u8], ext: &str) -> Option<Shrunk> {
    let ext = ext.to_lowercase();
    let format = match ext.as_str() {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "png" => ImageFormat::Png,
        "webp" => ImageFormat::WebP,
        "bmp" => ImageFormat::Bmp,
        _ => return None, // gif・svg などはそのまま
    };
    let mut reader = ImageReader::new(Cursor::new(data));
    reader.set_format(format);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let (w, h) = decoder.dimensions();
    let big = w.max(h) > MAX_SIDE;
    if !big && data.len() <= MAX_BYTES && format != ImageFormat::Bmp {
        return None;
    }
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(o) = orientation {
        img.apply_orientation(o);
    }
    if img.width().max(img.height()) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::CatmullRom);
    }
    let (out, out_ext) = if has_transparency(&img) {
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png).ok()?;
        (buf, "png")
    } else {
        let mut buf = Vec::new();
        let rgb = img.to_rgb8();
        JpegEncoder::new_with_quality(&mut buf, JPEG_QUALITY).encode_image(&rgb).ok()?;
        (buf, "jpg")
    };
    // 大きさが変わらず、ファイルも小さくならないなら元のまま（向きを直す必要があるときは縮めた方を使う）
    let rotated = orientation.map(|o| o != image::metadata::Orientation::NoTransforms).unwrap_or(false);
    if out.len() >= data.len() && !big && !rotated {
        return None;
    }
    Some(Shrunk { data: out, ext: out_ext.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    fn photo(w: u32, h: u32) -> Vec<u8> {
        // 写真っぽい（なめらかに変わる）画像
        let img = RgbImage::from_fn(w, h, |x, y| Rgb([(x * 7 % 256) as u8, (y * 5 % 256) as u8, ((x + y) % 256) as u8]));
        let mut buf = Vec::new();
        JpegEncoder::new_with_quality(&mut buf, 95).encode_image(&img).unwrap();
        buf
    }

    #[test]
    fn big_photo_becomes_2000px_jpeg() {
        let src = photo(4000, 3000);
        let s = shrink(&src, "JPG").unwrap();
        assert_eq!(s.ext, "jpg");
        let out = image::load_from_memory(&s.data).unwrap();
        assert_eq!((out.width(), out.height()), (2000, 1500));
        assert!(s.data.len() < src.len() / 2, "{} → {}", src.len(), s.data.len());
    }

    #[test]
    fn small_images_are_kept() {
        assert!(shrink(&photo(800, 600), "jpg").is_none());
        assert!(shrink(b"GIF89a....", "gif").is_none());
        assert!(shrink(b"<svg/>", "svg").is_none());
        assert!(shrink(b"not an image", "png").is_none());
    }

    #[test]
    fn transparent_png_stays_png_and_opaque_png_becomes_jpeg() {
        let t = RgbaImage::from_fn(3000, 1000, |x, _| Rgba([200, 30, 30, if x < 100 { 0 } else { 255 }]));
        let mut buf = Vec::new();
        DynamicImage::ImageRgba8(t).write_to(&mut Cursor::new(&mut buf), ImageFormat::Png).unwrap();
        let s = shrink(&buf, "png").unwrap();
        assert_eq!(s.ext, "png");
        assert_eq!(image::load_from_memory(&s.data).unwrap().width(), 2000);

        let o = RgbImage::from_fn(2400, 1800, |x, y| Rgb([(x % 256) as u8, (y % 256) as u8, 90]));
        let mut buf = Vec::new();
        DynamicImage::ImageRgb8(o).write_to(&mut Cursor::new(&mut buf), ImageFormat::Png).unwrap();
        let s = shrink(&buf, "png").unwrap();
        assert_eq!(s.ext, "jpg");
    }
}
