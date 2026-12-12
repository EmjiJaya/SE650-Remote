use std::io::Cursor;

use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage, RgbaImage};
use serde_json::{json, Value};

pub const MINI_WIDTH: u32 = 96;
pub const MINI_HEIGHT: u32 = 54;
pub const MINI_BYTES: usize = (MINI_WIDTH as usize) * (MINI_HEIGHT as usize) * 4;
pub const PIC_HEADER_SIZE: usize = 20;

pub fn standard_dims(standard: u32) -> Option<(usize, usize)> {
    match standard {
        0 | 1 => Some((1920, 1080)),
        2 | 3 => Some((1280, 720)),
        4 => Some((720, 576)),
        5 => Some((720, 480)),
        _ => None,
    }
}

pub fn decode_mini_to_png(raw: &[u8]) -> Result<Vec<u8>, String> {
    if raw.len() != MINI_BYTES {
        return Err(format!(
            "Expected {MINI_BYTES} bytes for .mini, got {}",
            raw.len()
        ));
    }
    let mut rgb = vec![0u8; (MINI_WIDTH as usize) * (MINI_HEIGHT as usize) * 3];
    for (i, px) in raw.chunks_exact(4).enumerate() {
        rgb[i * 3] = px[2];     // R
        rgb[i * 3 + 1] = px[1]; // G
        rgb[i * 3 + 2] = px[0]; // B
    }
    let img = RgbImage::from_raw(MINI_WIDTH, MINI_HEIGHT, rgb)
        .ok_or_else(|| "Failed to construct mini RgbImage".to_string())?;
    let mut out = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(img)
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(out.into_inner())
}

pub fn encode_image_to_mini(img: &DynamicImage) -> Vec<u8> {
    let resized = img
        .to_rgb8()
        .resize_exact_to_dynamic(MINI_WIDTH, MINI_HEIGHT);
    let rgb = resized.to_rgb8();
    let mut out = vec![0u8; MINI_BYTES];
    for (i, px) in rgb.as_raw().chunks_exact(3).enumerate() {
        out[i * 4] = px[2];     // B
        out[i * 4 + 1] = px[1]; // G
        out[i * 4 + 2] = px[0]; // R
        out[i * 4 + 3] = 0;
    }
    out
}

trait ResizeExt {
    fn resize_exact_to_dynamic(&self, w: u32, h: u32) -> DynamicImage;
}

impl ResizeExt for RgbImage {
    fn resize_exact_to_dynamic(&self, w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(image::imageops::resize(self, w, h, FilterType::Lanczos3))
    }
}

fn resize_canvas(
    img: &DynamicImage,
    target_w: u32,
    target_h: u32,
    mode: &str,
    keep_alpha: bool,
) -> DynamicImage {
    let base = if keep_alpha {
        DynamicImage::ImageRgba8(img.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
    };
    let (sw, sh) = base.dimensions();
    if sw == target_w && sh == target_h {
        return base;
    }
    if mode == "stretch" {
        return base.resize_exact(target_w, target_h, FilterType::Lanczos3);
    }
    if mode == "cover" {
        let scale = (target_w as f64 / sw as f64).max(target_h as f64 / sh as f64);
        let nw = (sw as f64 * scale).round().max(1.0) as u32;
        let nh = (sh as f64 * scale).round().max(1.0) as u32;
        let resized = base.resize_exact(nw, nh, FilterType::Lanczos3);
        let left = (nw.saturating_sub(target_w)) / 2;
        let top = (nh.saturating_sub(target_h)) / 2;
        return resized.crop_imm(left, top, target_w, target_h);
    }
    let scale = (target_w as f64 / sw as f64).min(target_h as f64 / sh as f64);
    let nw = (sw as f64 * scale).round().max(1.0) as u32;
    let nh = (sh as f64 * scale).round().max(1.0) as u32;
    let resized = base.resize_exact(nw, nh, FilterType::Lanczos3);
    let off_x = ((target_w - nw) / 2) as i64;
    let off_y = ((target_h - nh) / 2) as i64;
    if keep_alpha {
        let mut canvas = DynamicImage::ImageRgba8(RgbaImage::new(target_w, target_h));
        image::imageops::overlay(&mut canvas, &resized, off_x, off_y);
        canvas
    } else {
        let mut canvas = DynamicImage::ImageRgb8(RgbImage::new(target_w, target_h));
        image::imageops::overlay(&mut canvas, &resized, off_x, off_y);
        canvas
    }
}

pub struct UnpackedPic {
    pub version: u32,
    pub standard: u32,
    pub flags: u32,
    pub width: usize,
    pub height: usize,
    pub has_alpha: bool,
    pub y: Vec<i32>,
    pub cb: Vec<i32>,
    pub cr: Vec<i32>,
    pub cb_422: Vec<i32>,
    pub cr_422: Vec<i32>,
    pub alpha: Option<Vec<u8>>,
    pub raw_bytes: usize,
}

fn unpack_1080_uyvy(payload: &[u8]) -> Result<Vec<i32>, String> {
    let expected = 1080 * 1280 * 4;
    if payload.len() < expected {
        return Err(format!(
            "1080 .pic payload too short: {} < {expected}",
            payload.len()
        ));
    }
    let mut samples = vec![0i32; 1080 * 3840];
    for (idx, chunk) in payload[..expected].chunks_exact(4).enumerate() {
        let w = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        samples[idx * 3] = (w & 0x3FF) as i32;
        samples[idx * 3 + 1] = ((w >> 10) & 0x3FF) as i32;
        samples[idx * 3 + 2] = ((w >> 20) & 0x3FF) as i32;
    }
    let mut prog = vec![0i32; 1080 * 3840];
    let stride = 3840usize;
    for r in 0..540 {
        prog[(r * 2) * stride..(r * 2 + 1) * stride]
            .copy_from_slice(&samples[r * stride..(r + 1) * stride]);
        prog[(r * 2 + 1) * stride..(r * 2 + 2) * stride]
            .copy_from_slice(&samples[(540 + r) * stride..(540 + r + 1) * stride]);
    }
    Ok(prog)
}

pub fn unpack_pic_ycbcr(raw: &[u8]) -> Result<UnpackedPic, String> {
    if raw.len() < PIC_HEADER_SIZE {
        return Err(format!(".pic too short: {} bytes", raw.len()));
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]])
    };
    let version = read_u32(0);
    let std_raw = read_u32(4);
    let flags = read_u32(8);
    let standard = if version == 0 { 0 } else { std_raw & 0xFF };
    let (width, height) = standard_dims(standard)
        .ok_or_else(|| format!("Unsupported .pic standard ID: {standard}"))?;
    let payload = &raw[PIC_HEADER_SIZE..];
    let has_alpha = (flags & 0x02) != 0;

    let uyvy: Vec<i32> = if standard <= 1 {
        unpack_1080_uyvy(payload)?
    } else if standard <= 3 {
        let expected = width * height * 4;
        if payload.len() < expected {
            return Err(format!(
                "720p .pic payload too short: {} < {expected}",
                payload.len()
            ));
        }
        payload[..expected]
            .chunks_exact(2)
            .map(|c| (u16::from_le_bytes([c[0], c[1]]) & 0x3FF) as i32)
            .collect()
    } else {
        let expected = width * height * 4;
        if payload.len() < expected {
            return Err(format!(
                "SD .pic payload too short: {} < {expected}",
                payload.len()
            ));
        }
        let inter: Vec<i32> = payload[..expected]
            .chunks_exact(2)
            .map(|c| (u16::from_le_bytes([c[0], c[1]]) & 0x3FF) as i32)
            .collect();
        let stride = width * 2;
        let half = height / 2;
        let mut prog = vec![0i32; height * stride];
        for r in 0..half {
            prog[(r * 2) * stride..(r * 2 + 1) * stride]
                .copy_from_slice(&inter[r * stride..(r + 1) * stride]);
            prog[(r * 2 + 1) * stride..(r * 2 + 2) * stride]
                .copy_from_slice(&inter[(half + r) * stride..(half + r + 1) * stride]);
        }
        prog
    };

    let half_w = width / 2;
    let mut y = vec![0i32; height * width];
    let mut cb_422 = vec![0i32; height * half_w];
    let mut cr_422 = vec![0i32; height * half_w];

    for r in 0..height {
        let row_u = &uyvy[r * width * 2..(r + 1) * width * 2];
        for c in 0..half_w {
            cb_422[r * half_w + c] = row_u[c * 4];
            y[r * width + c * 2] = row_u[c * 4 + 1];
            cr_422[r * half_w + c] = row_u[c * 4 + 2];
            y[r * width + c * 2 + 1] = row_u[c * 4 + 3];
        }
    }

    let mut alpha: Option<Vec<u8>> = None;
    if has_alpha {
        let mut a_buf = vec![255u8; height * width];
        let mut cur_a: Option<(u8, u8)> = None;
        let mut cb_clean = cb_422.clone();
        let mut cr_clean = cr_422.clone();
        let mut prev_was_alpha = false;

        for r in 0..height {
            for c in 0..half_w {
                let idx = r * half_w + c;
                let cw0 = cb_422[idx];
                let cw1 = cr_422[idx];
                if !prev_was_alpha && ((cw0 & 1) != 0 || (r == 0 && c == 0)) {
                    let a0 = ((((cw0 & 0xFFE) << 1) as f64 / 1024.0) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    let a1 = ((((cw1 & 0xFFE) << 1) as f64 / 1024.0) * 255.0)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                    a_buf[r * width + c * 2] = a0;
                    a_buf[r * width + c * 2 + 1] = a1;
                    cur_a = Some((a0, a1));
                    cb_clean[idx] = if c > 0 { cb_clean[idx - 1] } else { 512 };
                    cr_clean[idx] = if c > 0 { cr_clean[idx - 1] } else { 512 };
                    prev_was_alpha = true;
                } else {
                    prev_was_alpha = false;
                    if let Some((a0, a1)) = cur_a {
                        a_buf[r * width + c * 2] = a0;
                        a_buf[r * width + c * 2 + 1] = a1;
                    }
                    cb_clean[idx] = cw0 & 0xFFE;
                    cr_clean[idx] = cw1 & 0xFFE;
                }
            }
        }
        cb_422 = cb_clean;
        cr_422 = cr_clean;
        alpha = Some(a_buf);
    }

    let mut cb = vec![0i32; height * width];
    let mut cr = vec![0i32; height * width];
    for r in 0..height {
        let src_row_cb = &cb_422[r * half_w..(r + 1) * half_w];
        let src_row_cr = &cr_422[r * half_w..(r + 1) * half_w];
        let dst_row_cb = &mut cb[r * width..(r + 1) * width];
        let dst_row_cr = &mut cr[r * width..(r + 1) * width];
        for c in 0..half_w {
            dst_row_cb[c * 2] = src_row_cb[c];
            dst_row_cr[c * 2] = src_row_cr[c];
            if c + 1 < half_w {
                dst_row_cb[c * 2 + 1] = (src_row_cb[c] + src_row_cb[c + 1]) >> 1;
                dst_row_cr[c * 2 + 1] = (src_row_cr[c] + src_row_cr[c + 1]) >> 1;
            } else {
                dst_row_cb[c * 2 + 1] = src_row_cb[c];
                dst_row_cr[c * 2 + 1] = src_row_cr[c];
            }
        }
    }

    Ok(UnpackedPic {
        version,
        standard,
        flags,
        width,
        height,
        has_alpha,
        y,
        cb,
        cr,
        cb_422,
        cr_422,
        alpha,
        raw_bytes: raw.len(),
    })
}

pub fn decode_pic_to_image(raw: &[u8]) -> Result<DynamicImage, String> {
    let dec = unpack_pic_ycbcr(raw)?;
    let n = dec.width * dec.height;
    let w = dec.width as u32;
    let h = dec.height as u32;

    if let Some(ref a_buf) = dec.alpha {
        let mut rgba = vec![0u8; n * 4];
        for i in 0..n {
            let y = (dec.y[i] as f32) * 0.0009765625 - 0.0625;
            let cb = (dec.cb[i] as f32) * 0.0009765625 - 0.5;
            let cr = (dec.cr[i] as f32) * 0.0009765625 - 0.5;
            let yt = y * 1.164;
            rgba[i * 4] = ((yt + 1.793 * cr) * 255.0).round().clamp(0.0, 255.0) as u8;
            rgba[i * 4 + 1] = ((yt - 0.213 * cb - 0.534 * cr) * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
            rgba[i * 4 + 2] = ((yt + 2.115 * cb) * 255.0).round().clamp(0.0, 255.0) as u8;
            rgba[i * 4 + 3] = a_buf[i];
        }
        let img = RgbaImage::from_raw(w, h, rgba)
            .ok_or_else(|| "Failed to build RGBA image".to_string())?;
        Ok(DynamicImage::ImageRgba8(img))
    } else {
        let mut rgb = vec![0u8; n * 3];
        for i in 0..n {
            let y = (dec.y[i] as f32) * 0.0009765625 - 0.0625;
            let cb = (dec.cb[i] as f32) * 0.0009765625 - 0.5;
            let cr = (dec.cr[i] as f32) * 0.0009765625 - 0.5;
            let yt = y * 1.164;
            rgb[i * 3] = ((yt + 1.793 * cr) * 255.0).round().clamp(0.0, 255.0) as u8;
            rgb[i * 3 + 1] = ((yt - 0.213 * cb - 0.534 * cr) * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
            rgb[i * 3 + 2] = ((yt + 2.115 * cb) * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        let img = RgbImage::from_raw(w, h, rgb)
            .ok_or_else(|| "Failed to build RGB image".to_string())?;
        Ok(DynamicImage::ImageRgb8(img))
    }
}

pub fn decode_pic_to_png(raw: &[u8]) -> Result<Vec<u8>, String> {
    let img = decode_pic_to_image(raw)?;
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .map_err(|e| format!("PNG encode failed: {e}"))?;
    Ok(out.into_inner())
}

pub fn encode_image_to_pic(
    img: &DynamicImage,
    standard: u32,
    resize_mode: &str,
) -> Result<Vec<u8>, String> {
    if standard > 3 {
        return Err(format!(
            "Encoding only supports HD standards 0/1 (1080) or 2/3 (720p), got {standard}"
        ));
    }
    let (width, height) = standard_dims(standard).unwrap();
    let has_alpha = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p[3] < 255);
    let prepared = resize_canvas(img, width as u32, height as u32, resize_mode, has_alpha);

    let n = width * height;
    let half_w = width / 2;
    let mut y_arr = vec![0i32; n];
    let mut cb_full = vec![0i32; n];
    let mut cr_full = vec![0i32; n];
    let mut a_arr = if has_alpha { Some(vec![0i32; n]) } else { None };

    if has_alpha {
        let rgba = prepared.to_rgba8();
        for (i, px) in rgba.as_raw().chunks_exact(4).enumerate() {
            let r = px[0] as f32 / 255.0;
            let g = px[1] as f32 / 255.0;
            let b = px[2] as f32 / 255.0;
            let yf = 0.183 * r + 0.614 * g + 0.062 * b;
            let cbf = -0.101 * r - 0.338 * g + 0.439 * b;
            let crf = 0.439 * r - 0.399 * g - 0.040 * b;
            y_arr[i] = ((yf * 1024.0 + 0.5).round() as i32 + 64).clamp(0, 1023);
            cb_full[i] = ((cbf * 1024.0 + 0.5).round() as i32 + 512).clamp(0, 1023);
            cr_full[i] = ((crf * 1024.0 + 0.5).round() as i32 + 512).clamp(0, 1023);
            if let Some(ref mut a) = a_arr {
                a[i] = (((px[3] as f32 / 255.0) * 1024.0 + 0.5).round() as i32).clamp(0, 1023);
            }
        }
    } else {
        let rgb = prepared.to_rgb8();
        for (i, px) in rgb.as_raw().chunks_exact(3).enumerate() {
            let r = px[0] as f32 / 255.0;
            let g = px[1] as f32 / 255.0;
            let b = px[2] as f32 / 255.0;
            let yf = 0.183 * r + 0.614 * g + 0.062 * b;
            let cbf = -0.101 * r - 0.338 * g + 0.439 * b;
            let crf = 0.439 * r - 0.399 * g - 0.040 * b;
            y_arr[i] = ((yf * 1024.0 + 0.5).round() as i32 + 64).clamp(0, 1023);
            cb_full[i] = ((cbf * 1024.0 + 0.5).round() as i32 + 512).clamp(0, 1023);
            cr_full[i] = ((crf * 1024.0 + 0.5).round() as i32 + 512).clamp(0, 1023);
        }
    }

    let mut cb_422 = vec![0i32; height * half_w];
    let mut cr_422 = vec![0i32; height * half_w];
    for r in 0..height {
        let row_cb = &cb_full[r * width..(r + 1) * width];
        let row_cr = &cr_full[r * width..(r + 1) * width];
        for c in 0..half_w {
            let x = c * 2;
            let prev_x = if x == 0 { 0 } else { x - 1 };
            let next_x = (x + 1).min(width - 1);
            cb_422[r * half_w + c] = (row_cb[prev_x] + (row_cb[x] << 1) + row_cb[next_x]) >> 2;
            cr_422[r * half_w + c] = (row_cr[prev_x] + (row_cr[x] << 1) + row_cr[next_x]) >> 2;
        }
    }

    if let Some(ref a) = a_arr {
        let mut prev_a = -1i32;
        let mut sent_alpha_prev = false;
        for r in 0..height {
            for c in 0..half_w {
                let ae = a[r * width + c * 2];
                let ao = a[r * width + c * 2 + 1];
                let changed = (ae != prev_a) || (r == 0 && c == 0);
                let idx = r * half_w + c;
                if !sent_alpha_prev && changed {
                    cb_422[idx] = ((ae >> 1) & 0xFFE) | 1;
                    cr_422[idx] = ((ao >> 1) & 0xFFE) | 1;
                    prev_a = ae;
                    sent_alpha_prev = true;
                } else {
                    cb_422[idx] &= 0xFFE;
                    cr_422[idx] &= 0xFFE;
                    sent_alpha_prev = false;
                }
            }
        }
    }

    let stride = width * 2;
    let mut uyvy = vec![0i32; height * stride];
    for r in 0..height {
        let out_row = &mut uyvy[r * stride..(r + 1) * stride];
        for c in 0..half_w {
            out_row[c * 4] = cb_422[r * half_w + c] & 0x3FF;
            out_row[c * 4 + 1] = y_arr[r * width + c * 2] & 0x3FF;
            out_row[c * 4 + 2] = cr_422[r * half_w + c] & 0x3FF;
            out_row[c * 4 + 3] = y_arr[r * width + c * 2 + 1] & 0x3FF;
        }
    }

    let flags = (1u32 << 16) | if has_alpha { 2 } else { 0 };
    let mut header = Vec::with_capacity(20);
    header.extend_from_slice(&1u32.to_le_bytes());
    header.extend_from_slice(&standard.to_le_bytes());
    header.extend_from_slice(&flags.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());
    header.extend_from_slice(&0u32.to_le_bytes());

    if standard <= 1 {
        let mut inter = vec![0i32; height * stride];
        for r in 0..540 {
            inter[r * stride..(r + 1) * stride]
                .copy_from_slice(&uyvy[(r * 2) * stride..(r * 2 + 1) * stride]);
            inter[(540 + r) * stride..(540 + r + 1) * stride]
                .copy_from_slice(&uyvy[(r * 2 + 1) * stride..(r * 2 + 2) * stride]);
        }
        let mut out = Vec::with_capacity(20 + 1080 * 1280 * 4);
        out.extend_from_slice(&header);
        for chunk in inter.chunks_exact(3) {
            let w = (chunk[0] as u32) | ((chunk[1] as u32) << 10) | ((chunk[2] as u32) << 20);
            out.extend_from_slice(&w.to_le_bytes());
        }
        Ok(out)
    } else {
        let mut out = Vec::with_capacity(20 + uyvy.len() * 2);
        out.extend_from_slice(&header);
        for &v in &uyvy {
            out.extend_from_slice(&(v as u16).to_le_bytes());
        }
        Ok(out)
    }
}

fn round_n(val: f64, decimals: i32) -> f64 {
    let f = 10f64.powi(decimals);
    let r = (val * f).round() / f;
    if r == 0.0 { 0.0 } else { r }
}

fn percentile_sorted(sorted: &[i32], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let pos = (pct / 100.0) * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let frac = pos - lo as f64;
    sorted[lo] as f64 * (1.0 - frac) + sorted[hi] as f64 * frac
}

pub fn analyze_pic_10bit(raw: &[u8]) -> Result<Value, String> {
    let dec = unpack_pic_ycbcr(raw)?;
    let n_y = dec.y.len() as f64;
    let mut y_min = i32::MAX;
    let mut y_max = i32::MIN;
    let mut y_sum = 0f64;
    let mut y_below = 0usize;
    let mut y_above = 0usize;
    let mut hist_y = vec![0u32; 256];

    for &v in &dec.y {
        if v < y_min { y_min = v; }
        if v > y_max { y_max = v; }
        y_sum += v as f64;
        if v < 64 { y_below += 1; }
        if v > 940 { y_above += 1; }
        let bin = ((v >> 2).clamp(0, 255)) as usize;
        hist_y[bin] += 1;
    }
    let y_mean = y_sum / n_y;
    let y_var = dec.y.iter().map(|&v| {
        let d = v as f64 - y_mean;
        d * d
    }).sum::<f64>() / n_y;
    let y_std = y_var.sqrt();

    let mut y_sorted = dec.y.clone();
    y_sorted.sort_unstable();
    let p1 = percentile_sorted(&y_sorted, 1.0);
    let p50 = percentile_sorted(&y_sorted, 50.0);
    let p99 = percentile_sorted(&y_sorted, 99.0);

    let ire = |code: f64| -> f64 { round_n((code - 64.0) / 876.0 * 100.0, 2) };

    let analyze_chroma = |arr: &[i32]| -> (i32, i32, f64, f64, f64, Vec<u32>) {
        let n = arr.len() as f64;
        let mut mn = i32::MAX;
        let mut mx = i32::MIN;
        let mut sum = 0f64;
        let mut below = 0usize;
        let mut above = 0usize;
        let mut hist = vec![0u32; 256];
        for &v in arr {
            if v < mn { mn = v; }
            if v > mx { mx = v; }
            sum += v as f64;
            if v < 64 { below += 1; }
            if v > 960 { above += 1; }
            let bin = ((v >> 2).clamp(0, 255)) as usize;
            hist[bin] += 1;
        }
        let mean = sum / n;
        (
            mn,
            mx,
            mean,
            round_n(below as f64 / n * 100.0, 3),
            round_n(above as f64 / n * 100.0, 3),
            hist,
        )
    };

    let (cb_min, cb_max, cb_mean, cb_below, cb_above, hist_cb) = analyze_chroma(&dec.cb_422);
    let (cr_min, cr_max, cr_mean, cr_below, cr_above, hist_cr) = analyze_chroma(&dec.cr_422);

    Ok(json!({
        "version": dec.version,
        "standard": dec.standard,
        "flags": dec.flags,
        "has_alpha": dec.has_alpha,
        "width": dec.width,
        "height": dec.height,
        "raw_bytes": dec.raw_bytes,
        "y": {
            "min": y_min,
            "max": y_max,
            "mean": round_n(y_mean, 2),
            "std": round_n(y_std, 2),
            "p1": round_n(p1, 1),
            "p50": round_n(p50, 1),
            "p99": round_n(p99, 1),
            "ire_min": ire(y_min as f64),
            "ire_max": ire(y_max as f64),
            "ire_mean": ire(y_mean),
            "below_legal_pct": round_n(y_below as f64 / n_y * 100.0, 3),
            "above_legal_pct": round_n(y_above as f64 / n_y * 100.0, 3),
        },
        "cb": {
            "min": cb_min,
            "max": cb_max,
            "mean": round_n(cb_mean, 2),
            "offset_from_512": round_n(cb_mean - 512.0, 2),
            "below_legal_pct": cb_below,
            "above_legal_pct": cb_above,
        },
        "cr": {
            "min": cr_min,
            "max": cr_max,
            "mean": round_n(cr_mean, 2),
            "offset_from_512": round_n(cr_mean - 512.0, 2),
            "below_legal_pct": cr_below,
            "above_legal_pct": cr_above,
        },
        "hist_y": hist_y,
        "hist_cb": hist_cb,
        "hist_cr": hist_cr,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mini_roundtrip() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(160, 90, image::Rgb([12, 128, 240])));
        let mini = encode_image_to_mini(&img);
        assert_eq!(mini.len(), MINI_BYTES);
        let png = decode_mini_to_png(&mini).expect("mini png decode");
        assert!(png.starts_with(b"\x89PNG"));
    }

    #[test]
    fn test_pic_720_and_1080_roundtrip() {
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(320, 180, image::Rgb([200, 100, 50])));
        let pic_720 = encode_image_to_pic(&img, 2, "fit").expect("720 encode");
        assert_eq!(pic_720.len(), 20 + 1280 * 720 * 4);
        let stats_720 = analyze_pic_10bit(&pic_720).expect("720 analyze");
        assert_eq!(stats_720["width"], 1280);
        assert_eq!(stats_720["height"], 720);

        let pic_1080 = encode_image_to_pic(&img, 0, "cover").expect("1080 encode");
        assert_eq!(pic_1080.len(), 20 + 1080 * 1280 * 4);
        let png_1080 = decode_pic_to_png(&pic_1080).expect("1080 decode");
        assert!(png_1080.starts_with(b"\x89PNG"));
    }
}
