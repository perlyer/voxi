use std::io::Cursor;

use image::{codecs::jpeg::JpegEncoder, DynamicImage, Rgba, RgbaImage};
use voxi_domain::{AnnotationItem, AnnotationsV1, RedactStyle};

const MAX_STROKE_PX: i32 = 256;
const MAX_POLYLINE_POINTS: usize = 10_000;

fn clamp_norm(v: f64) -> Option<f64> {
    v.is_finite().then(|| v.clamp(-0.5, 1.5))
}

fn clamp_stroke_px(norm: f64, max_dim: u32, min_px: i32, factor: f64) -> Option<i32> {
    if !norm.is_finite() || norm < 0.0 {
        return None;
    }
    let cap = ((max_dim / 10) as i32).clamp(min_px.max(1), MAX_STROKE_PX);
    let raw = (norm * f64::from(max_dim) * factor).round();
    if !raw.is_finite() {
        return Some(cap);
    }
    Some((raw as i32).clamp(min_px.max(1), cap))
}

pub fn flatten_annotated_image(
    src_image_bytes: &[u8],
    annotations: &AnnotationsV1,
    max_dimension: Option<u32>,
) -> Result<(u32, u32, Vec<u8>), String> {
    let decoded = image::load_from_memory(src_image_bytes)
        .map_err(|e| format!("Decode source screenshot: {e}"))?;
    let mut img: RgbaImage = decoded.to_rgba8();
    let (native_w, native_h) = img.dimensions();
    if native_w == 0 || native_h == 0 {
        return Err("Screenshot has zero dimensions".to_owned());
    }

    // 1. Apply destructive redactions at FULL native resolution BEFORE any downscaling
    // so resize interpolation can never bleed unredacted border pixels outside the box.
    for item in &annotations.items {
        if let AnnotationItem::Redact {
            x,
            y,
            w: rw,
            h: rh,
            style,
            ..
        } = item
        {
            if x.is_finite() && y.is_finite() && rw.is_finite() && rh.is_finite() {
                apply_redact(&mut img, *x, *y, *rw, *rh, *style);
            }
        }
    }

    // 2. Downscale after redactions are permanently baked into the pixel buffer.
    if let Some(cap) = max_dimension {
        let longest = native_w.max(native_h);
        if longest > cap.max(64) {
            let scale = f64::from(cap.max(64)) / f64::from(longest);
            let nw = ((f64::from(native_w) * scale).round() as u32).max(1);
            let nh = ((f64::from(native_h) * scale).round() as u32).max(1);
            img = DynamicImage::ImageRgba8(img)
                .resize_exact(nw, nh, image::imageops::FilterType::Triangle)
                .to_rgba8();
        }
    }

    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Err("Screenshot has zero dimensions".to_owned());
    }

    // 3. Render vector markup layers with strict finite/range clamping.
    let max_dim = w.max(h);
    for item in &annotations.items {
        match item {
            AnnotationItem::Highlight {
                points,
                color,
                stroke_width,
                ..
            } => {
                let Some(radius) = clamp_stroke_px(*stroke_width, max_dim, 4, 1.0) else {
                    continue;
                };
                let c = parse_hex_color(color, 95);
                draw_highlight_polyline(&mut img, points, c, radius);
            }
            AnnotationItem::Pen {
                points,
                color,
                stroke_width,
                ..
            } => {
                let Some(radius) = clamp_stroke_px(*stroke_width, max_dim, 1, 0.5) else {
                    continue;
                };
                let c = parse_hex_color(color, 255);
                draw_polyline(&mut img, points, c, radius, false);
            }
            AnnotationItem::Rect {
                x,
                y,
                w: rw,
                h: rh,
                color,
                stroke_width,
                ..
            } => {
                if !(x.is_finite() && y.is_finite() && rw.is_finite() && rh.is_finite()) {
                    continue;
                }
                let Some(thickness) = clamp_stroke_px(*stroke_width, max_dim, 2, 1.0) else {
                    continue;
                };
                let c = parse_hex_color(color, 255);
                draw_rect_outline(&mut img, *x, *y, *rw, *rh, c, thickness);
            }
            AnnotationItem::Arrow {
                x1,
                y1,
                x2,
                y2,
                color,
                stroke_width,
                ..
            } => {
                let (Some(cx1), Some(cy1), Some(cx2), Some(cy2)) = (
                    clamp_norm(*x1),
                    clamp_norm(*y1),
                    clamp_norm(*x2),
                    clamp_norm(*y2),
                ) else {
                    continue;
                };
                let Some(radius) = clamp_stroke_px(*stroke_width, max_dim, 2, 0.5) else {
                    continue;
                };
                let c = parse_hex_color(color, 255);
                draw_arrow(&mut img, cx1, cy1, cx2, cy2, c, radius);
            }
            AnnotationItem::Text {
                x,
                y,
                text,
                color,
                font_size,
                ..
            } => {
                let (Some(cx), Some(cy)) = (clamp_norm(*x), clamp_norm(*y)) else {
                    continue;
                };
                if !font_size.is_finite() || *font_size < 0.0 {
                    continue;
                }
                let c = parse_hex_color(color, 255);
                draw_text_badge(&mut img, cx, cy, text, c, *font_size);
            }
            AnnotationItem::Redact { .. } => {}
        }
    }

    Ok((w, h, img.into_raw()))
}

pub fn flatten_annotated_jpeg(
    src_image_bytes: &[u8],
    annotations: &AnnotationsV1,
    max_dimension: Option<u32>,
    quality: u8,
) -> Result<Vec<u8>, String> {
    let (w, h, rgba) = flatten_annotated_image(src_image_bytes, annotations, max_dimension)?;
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for px in rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    let mut out = Cursor::new(Vec::with_capacity(64 * 1024));
    let mut enc = JpegEncoder::new_with_quality(&mut out, quality);
    enc.encode(&rgb, w, h, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("Encode flattened JPEG: {e}"))?;
    Ok(out.into_inner())
}

fn norm_rect_to_px(img_w: u32, img_h: u32, x: f64, y: f64, w: f64, h: f64) -> (i32, i32, i32, i32) {
    if !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite()) {
        return (0, 0, 0, 0);
    }
    let raw_x0 = x.min(x + w);
    let raw_x1 = x.max(x + w);
    let raw_y0 = y.min(y + h);
    let raw_y1 = y.max(y + h);
    let nx0 = raw_x0.clamp(0.0, 1.0);
    let nx1 = raw_x1.clamp(0.0, 1.0);
    let ny0 = raw_y0.clamp(0.0, 1.0);
    let ny1 = raw_y1.clamp(0.0, 1.0);
    let x0 = (nx0 * f64::from(img_w)).round() as i32;
    let y0 = (ny0 * f64::from(img_h)).round() as i32;
    let x1 = (nx1 * f64::from(img_w)).round() as i32;
    let y1 = (ny1 * f64::from(img_h)).round() as i32;
    (
        x0.clamp(0, img_w as i32),
        y0.clamp(0, img_h as i32),
        x1.clamp(0, img_w as i32),
        y1.clamp(0, img_h as i32),
    )
}

fn norm_redact_rect_to_px(
    img_w: u32,
    img_h: u32,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> (i32, i32, i32, i32) {
    if !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite())
        || img_w == 0
        || img_h == 0
    {
        return (0, 0, 0, 0);
    }
    let raw_x0 = x.min(x + w);
    let raw_x1 = x.max(x + w);
    let raw_y0 = y.min(y + h);
    let raw_y1 = y.max(y + h);
    if raw_x1 <= 0.0
        || raw_x0 >= 1.0
        || raw_y1 <= 0.0
        || raw_y0 >= 1.0
        || (raw_x1 - raw_x0) <= 0.0
        || (raw_y1 - raw_y0) <= 0.0
    {
        return (0, 0, 0, 0);
    }
    let nx0 = raw_x0.clamp(0.0, 1.0);
    let nx1 = raw_x1.clamp(0.0, 1.0);
    let ny0 = raw_y0.clamp(0.0, 1.0);
    let ny1 = raw_y1.clamp(0.0, 1.0);
    let iw = img_w as i32;
    let ih = img_h as i32;
    // Expand outward with floor/ceil so sub-pixel edges are never shrunk inward.
    let mut x0 = (nx0 * f64::from(img_w)).floor() as i32;
    let mut y0 = (ny0 * f64::from(img_h)).floor() as i32;
    let mut x1 = (nx1 * f64::from(img_w)).ceil() as i32;
    let mut y1 = (ny1 * f64::from(img_h)).ceil() as i32;
    x0 = x0.clamp(0, iw);
    y0 = y0.clamp(0, ih);
    x1 = x1.clamp(0, iw);
    y1 = y1.clamp(0, ih);
    if x1 <= x0 {
        if x0 < iw {
            x1 = x0 + 1;
        } else {
            x0 = iw - 1;
            x1 = iw;
        }
    }
    if y1 <= y0 {
        if y0 < ih {
            y1 = y0 + 1;
        } else {
            y0 = ih - 1;
            y1 = ih;
        }
    }
    (x0, y0, x1, y1)
}

fn apply_redact(img: &mut RgbaImage, x: f64, y: f64, w: f64, h: f64, style: RedactStyle) {
    let (img_w, img_h) = img.dimensions();
    let (x0, y0, x1, y1) = norm_redact_rect_to_px(img_w, img_h, x, y, w, h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }

    match style {
        RedactStyle::Solid => {
            for py in y0..y1 {
                for px in x0..x1 {
                    img.put_pixel(px as u32, py as u32, Rgba([10, 10, 12, 255]));
                }
            }
        }
        RedactStyle::Pixelate => {
            let block = ((img_w.max(img_h) / 80) as i32).clamp(12, 24);
            let width = x1 - x0;
            let height = y1 - y0;
            // Distribute pixels evenly across `cols`/`rows` blocks so trailing 1px strips
            // are merged into the final block instead of remaining unmixed.
            let cols = (width / block).max(1);
            let rows = (height / block).max(1);
            for r in 0..rows {
                let by = y0 + (r * height) / rows;
                let by_end = y0 + ((r + 1) * height) / rows;
                for c in 0..cols {
                    let bx = x0 + (c * width) / cols;
                    let bx_end = x0 + ((c + 1) * width) / cols;
                    let mut sum = [0u64; 3];
                    let mut count = 0u64;
                    for py in by..by_end {
                        for px in bx..bx_end {
                            let p = img.get_pixel(px as u32, py as u32).0;
                            sum[0] += u64::from(p[0]);
                            sum[1] += u64::from(p[1]);
                            sum[2] += u64::from(p[2]);
                            count += 1;
                        }
                    }
                    let fill = if count <= 1 {
                        // A 1x1 cell cannot be obscured by self-averaging; overwrite solidly.
                        Rgba([10, 10, 12, 255])
                    } else {
                        Rgba([
                            (sum[0] / count) as u8,
                            (sum[1] / count) as u8,
                            (sum[2] / count) as u8,
                            255,
                        ])
                    };
                    for py in by..by_end {
                        for px in bx..bx_end {
                            img.put_pixel(px as u32, py as u32, fill);
                        }
                    }
                }
            }
        }
    }
}

fn parse_hex_color(hex: &str, alpha: u8) -> Rgba<u8> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.is_ascii() && clean.len() >= 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return Rgba([r, g, b, alpha]);
        }
    }
    Rgba([255, 107, 0, alpha])
}

fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>) {
    let (w, h) = img.dimensions();
    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
        return;
    }
    let a = u16::from(color[3]);
    if a == 255 {
        img.put_pixel(x as u32, y as u32, color);
        return;
    }
    if a == 0 {
        return;
    }
    let dst = img.get_pixel(x as u32, y as u32).0;
    let inv = 255 - a;
    let r = ((u16::from(color[0]) * a + u16::from(dst[0]) * inv) / 255) as u8;
    let g = ((u16::from(color[1]) * a + u16::from(dst[1]) * inv) / 255) as u8;
    let b = ((u16::from(color[2]) * a + u16::from(dst[2]) * inv) / 255) as u8;
    img.put_pixel(x as u32, y as u32, Rgba([r, g, b, 255]));
}

fn draw_disc(img: &mut RgbaImage, cx: i32, cy: i32, radius: i32, color: Rgba<u8>) {
    let radius = radius.clamp(1, MAX_STROKE_PX);
    let r2 = i64::from(radius) * i64::from(radius);
    for dy in -radius..=radius {
        let dy64 = i64::from(dy);
        for dx in -radius..=radius {
            let dx64 = i64::from(dx);
            if dx64 * dx64 + dy64 * dy64 <= r2 {
                blend_pixel(img, cx.saturating_add(dx), cy.saturating_add(dy), color);
            }
        }
    }
}

fn draw_segment(
    img: &mut RgbaImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    color: Rgba<u8>,
) {
    let (w, h) = img.dimensions();
    let max_steps = (w.max(h) as i32).saturating_mul(2).max(1);
    let dx = (i64::from(x1) - i64::from(x0)) as f64;
    let dy = (i64::from(y1) - i64::from(y0)) as f64;
    let steps = (dx.hypot(dy).ceil().clamp(1.0, f64::from(max_steps))) as i32;
    for i in 0..=steps {
        let t = f64::from(i) / f64::from(steps);
        let px = (f64::from(x0) + dx * t).round() as i32;
        let py = (f64::from(y0) + dy * t).round() as i32;
        draw_disc(img, px, py, radius, color);
    }
}

fn draw_highlight_polyline(img: &mut RgbaImage, points: &[[f64; 2]], color: Rgba<u8>, radius: i32) {
    let radius = radius.clamp(1, MAX_STROKE_PX);
    let (w, h) = img.dimensions();
    let iw = w as i32;
    let ih = h as i32;
    let px_pts: Vec<(i32, i32)> = points
        .iter()
        .take(MAX_POLYLINE_POINTS)
        .filter_map(|p| {
            let cx = clamp_norm(p[0])?;
            let cy = clamp_norm(p[1])?;
            Some((
                (cx * f64::from(w)).round() as i32,
                (cy * f64::from(h)).round() as i32,
            ))
        })
        .collect();
    if px_pts.is_empty() {
        return;
    }

    let min_x = px_pts
        .iter()
        .map(|p| p.0)
        .min()
        .unwrap_or(0)
        .saturating_sub(radius)
        .max(0);
    let max_x = px_pts
        .iter()
        .map(|p| p.0)
        .max()
        .unwrap_or(0)
        .saturating_add(radius)
        .min(iw - 1);
    let min_y = px_pts
        .iter()
        .map(|p| p.1)
        .min()
        .unwrap_or(0)
        .saturating_sub(radius)
        .max(0);
    let max_y = px_pts
        .iter()
        .map(|p| p.1)
        .max()
        .unwrap_or(0)
        .saturating_add(radius)
        .min(ih - 1);
    if max_x < min_x || max_y < min_y {
        return;
    }

    // Build a single coverage mask so overlapping discs blend onto the image only once.
    let bw = (max_x - min_x + 1) as usize;
    let bh = (max_y - min_y + 1) as usize;
    let Some(mask_len) = bw.checked_mul(bh) else {
        return;
    };
    let mut mask = vec![0_u8; mask_len];
    let r2 = i64::from(radius) * i64::from(radius);
    let mark_disc = |mask: &mut [u8], cx: i32, cy: i32| {
        let x0 = cx.saturating_sub(radius).max(min_x);
        let x1 = cx.saturating_add(radius).min(max_x);
        let y0 = cy.saturating_sub(radius).max(min_y);
        let y1 = cy.saturating_add(radius).min(max_y);
        for py in y0..=y1 {
            let dy = i64::from(py) - i64::from(cy);
            let row = (py - min_y) as usize * bw;
            for px in x0..=x1 {
                let dx = i64::from(px) - i64::from(cx);
                if dx * dx + dy * dy <= r2 {
                    mask[row + (px - min_x) as usize] = 1;
                }
            }
        }
    };

    let max_steps = (w.max(h) as i32).saturating_mul(2).max(1);
    if px_pts.len() == 1 {
        mark_disc(&mut mask, px_pts[0].0, px_pts[0].1);
    } else {
        for pair in px_pts.windows(2) {
            let (x0, y0) = pair[0];
            let (x1, y1) = pair[1];
            let dx = (i64::from(x1) - i64::from(x0)) as f64;
            let dy = (i64::from(y1) - i64::from(y0)) as f64;
            let steps = (dx.hypot(dy).ceil().clamp(1.0, f64::from(max_steps))) as i32;
            for i in 0..=steps {
                let t = f64::from(i) / f64::from(steps);
                mark_disc(
                    &mut mask,
                    (f64::from(x0) + dx * t).round() as i32,
                    (f64::from(y0) + dy * t).round() as i32,
                );
            }
        }
    }

    for my in 0..bh {
        let py = min_y + my as i32;
        let row = my * bw;
        for mx in 0..bw {
            if mask[row + mx] != 0 {
                blend_pixel(img, min_x + mx as i32, py, color);
            }
        }
    }
}

fn draw_polyline(
    img: &mut RgbaImage,
    points: &[[f64; 2]],
    color: Rgba<u8>,
    radius: i32,
    _flat_alpha: bool,
) {
    let (w, h) = img.dimensions();
    let px_pts: Vec<(i32, i32)> = points
        .iter()
        .take(MAX_POLYLINE_POINTS)
        .filter_map(|p| {
            let cx = clamp_norm(p[0])?;
            let cy = clamp_norm(p[1])?;
            Some((
                (cx * f64::from(w)).round() as i32,
                (cy * f64::from(h)).round() as i32,
            ))
        })
        .collect();
    if px_pts.is_empty() {
        return;
    }
    if px_pts.len() == 1 {
        draw_disc(img, px_pts[0].0, px_pts[0].1, radius, color);
        return;
    }
    for pair in px_pts.windows(2) {
        draw_segment(
            img, pair[0].0, pair[0].1, pair[1].0, pair[1].1, radius, color,
        );
    }
}

fn draw_rect_outline(
    img: &mut RgbaImage,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    color: Rgba<u8>,
    thickness: i32,
) {
    let (img_w, img_h) = img.dimensions();
    let (x0, y0, x1, y1) = norm_rect_to_px(img_w, img_h, x, y, w, h);
    let r = (thickness / 2).max(1);
    draw_segment(img, x0, y0, x1, y0, r, color);
    draw_segment(img, x1, y0, x1, y1, r, color);
    draw_segment(img, x1, y1, x0, y1, r, color);
    draw_segment(img, x0, y1, x0, y0, r, color);
}

fn draw_arrow(
    img: &mut RgbaImage,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    color: Rgba<u8>,
    radius: i32,
) {
    let (w, h) = img.dimensions();
    let px1 = (x1 * f64::from(w)).round() as i32;
    let py1 = (y1 * f64::from(h)).round() as i32;
    let px2 = (x2 * f64::from(w)).round() as i32;
    let py2 = (y2 * f64::from(h)).round() as i32;
    draw_segment(img, px1, py1, px2, py2, radius, color);

    let dx = (i64::from(px2) - i64::from(px1)) as f64;
    let dy = (i64::from(py2) - i64::from(py1)) as f64;
    let len = dx.hypot(dy);
    if len < 4.0 {
        return;
    }
    let angle = dy.atan2(dx);
    let head_len = (f64::from(radius) * 5.5).clamp(14.0, 34.0);
    let spread = 0.45;
    for sign in [-1.0_f64, 1.0_f64] {
        let a = angle + std::f64::consts::PI + sign * spread;
        let hx = (f64::from(px2) + a.cos() * head_len).round() as i32;
        let hy = (f64::from(py2) + a.sin() * head_len).round() as i32;
        draw_segment(img, px2, py2, hx, hy, radius, color);
    }
}

fn draw_text_badge(
    img: &mut RgbaImage,
    x: f64,
    y: f64,
    text: &str,
    color: Rgba<u8>,
    font_size_norm: f64,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let (w, h) = img.dimensions();
    let px = (x * f64::from(w)).round() as i32;
    let py = (y * f64::from(h)).round() as i32;
    let scale = ((font_size_norm * f64::from(h) / 7.0).round() as i32).clamp(2, 5);
    let char_count = trimmed.chars().count().min(64) as i32;
    let pad = scale * 2;
    let bw = char_count * 6 * scale + pad * 2;
    let bh = 7 * scale + pad * 2;

    for yy in py..(py + bh) {
        for xx in px..(px + bw) {
            blend_pixel(img, xx, yy, Rgba([10, 10, 12, 220]));
        }
    }
    // Thin border
    for xx in px..(px + bw) {
        blend_pixel(img, xx, py, color);
        blend_pixel(img, xx, py + bh - 1, color);
    }
    for yy in py..(py + bh) {
        blend_pixel(img, px, yy, color);
        blend_pixel(img, px + bw - 1, yy, color);
    }

    let mut cx = px + pad;
    let cy = py + pad;
    for ch in trimmed.chars().take(64) {
        let glyph = bitmap_5x7(ch);
        for (row_idx, bits) in glyph.iter().enumerate() {
            for col_idx in 0..5 {
                if (bits >> (4 - col_idx)) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            blend_pixel(
                                img,
                                cx + col_idx * scale + sx,
                                cy + (row_idx as i32) * scale + sy,
                                color,
                            );
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
    }
}

fn bitmap_5x7(ch: char) -> [u8; 7] {
    let upper = ch.to_uppercase().next().unwrap_or(ch);
    match upper {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        // Russian Cyrillic uppercase (А–Я, Ё)
        'А' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'Б' => [0x1F, 0x10, 0x10, 0x1E, 0x11, 0x11, 0x1E],
        'В' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'Г' => [0x1F, 0x10, 0x10, 0x10, 0x10, 0x10, 0x10],
        'Д' => [0x06, 0x0A, 0x0A, 0x0A, 0x0A, 0x1F, 0x11],
        'Е' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'Ё' => [0x0A, 0x00, 0x1F, 0x10, 0x1E, 0x10, 0x1F],
        'Ж' => [0x15, 0x15, 0x0E, 0x04, 0x0E, 0x15, 0x15],
        'З' => [0x0E, 0x11, 0x01, 0x06, 0x01, 0x11, 0x0E],
        'И' => [0x11, 0x11, 0x13, 0x15, 0x19, 0x11, 0x11],
        'Й' => [0x0A, 0x04, 0x11, 0x13, 0x15, 0x19, 0x11],
        'К' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'Л' => [0x07, 0x09, 0x09, 0x09, 0x09, 0x09, 0x11],
        'М' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'Н' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'О' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'П' => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x11],
        'Р' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'С' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'Т' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'У' => [0x11, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x1C],
        'Ф' => [0x0E, 0x15, 0x15, 0x15, 0x0E, 0x04, 0x04],
        'Х' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Ц' => [0x12, 0x12, 0x12, 0x12, 0x12, 0x1F, 0x01],
        'Ч' => [0x11, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x01],
        'Ш' => [0x15, 0x15, 0x15, 0x15, 0x15, 0x15, 0x1F],
        'Щ' => [0x15, 0x15, 0x15, 0x15, 0x15, 0x1F, 0x01],
        'Ъ' => [0x18, 0x08, 0x08, 0x0E, 0x09, 0x09, 0x0E],
        'Ы' => [0x11, 0x11, 0x19, 0x15, 0x15, 0x19, 0x11],
        'Ь' => [0x10, 0x10, 0x1E, 0x11, 0x11, 0x11, 0x1E],
        'Э' => [0x0E, 0x11, 0x01, 0x0F, 0x01, 0x11, 0x0E],
        'Ю' => [0x12, 0x15, 0x15, 0x1D, 0x15, 0x15, 0x12],
        'Я' => [0x0F, 0x11, 0x11, 0x0F, 0x05, 0x09, 0x11],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x04, 0x04, 0x08],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        ';' => [0x00, 0x0C, 0x0C, 0x00, 0x04, 0x04, 0x08],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '=' => [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00],
        '_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x00, 0x04, 0x04],
        '?' => [0x0E, 0x11, 0x01, 0x06, 0x04, 0x00, 0x04],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '%' => [0x19, 0x1A, 0x02, 0x04, 0x08, 0x0B, 0x13],
        '#' => [0x0A, 0x0A, 0x1F, 0x0A, 0x1F, 0x0A, 0x0A],
        '@' => [0x0E, 0x11, 0x17, 0x15, 0x17, 0x10, 0x0E],
        '\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        '"' => [0x0A, 0x0A, 0x14, 0x00, 0x00, 0x00, 0x00],
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::encode_rgba_to_jpeg;
    use voxi_domain::AnnotationItem;

    #[test]
    fn flatten_bakes_solid_redaction_and_vector_shapes() {
        let mut src_rgba = vec![255u8; 200 * 100 * 4];
        for px in src_rgba.chunks_exact_mut(4) {
            px[0] = 240;
            px[1] = 240;
            px[2] = 240;
            px[3] = 255;
        }
        let jpg = encode_rgba_to_jpeg(&src_rgba, 200, 100, 90).unwrap();
        let annotations = AnnotationsV1 {
            schema_version: 1,
            items: vec![
                AnnotationItem::Redact {
                    id: "r1".to_owned(),
                    x: 0.0,
                    y: 0.0,
                    w: 0.5,
                    h: 0.5,
                    style: RedactStyle::Solid,
                },
                AnnotationItem::Rect {
                    id: "b1".to_owned(),
                    x: 0.6,
                    y: 0.2,
                    w: 0.3,
                    h: 0.6,
                    color: "#ff6b00".to_owned(),
                    stroke_width: 0.02,
                },
            ],
        };

        let (w, h, out_rgba) = flatten_annotated_image(&jpg, &annotations, None).unwrap();
        assert_eq!((w, h), (200, 100));
        // Inside solid redaction box (10, 10) -> dark (#0a0a0c)
        let idx = ((10 * 200 + 10) * 4) as usize;
        assert!(out_rgba[idx] < 20 && out_rgba[idx + 1] < 20 && out_rgba[idx + 2] < 20);
        // Outside redaction box (180, 90) -> still bright
        let idx2 = ((90 * 200 + 180) * 4) as usize;
        assert!(out_rgba[idx2] > 200);
    }

    #[test]
    fn flatten_renders_cyrillic_text_without_fallback_boxes() {
        let fallback_box = [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F];
        for ch in "АБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдёжз".chars()
        {
            assert_ne!(
                bitmap_5x7(ch),
                fallback_box,
                "Cyrillic char '{ch}' fell back to placeholder box"
            );
        }
        let src_rgba = vec![240u8; 320 * 160 * 4];
        let jpg = encode_rgba_to_jpeg(&src_rgba, 320, 160, 90).unwrap();
        let annotations = AnnotationsV1 {
            schema_version: 1,
            items: vec![AnnotationItem::Text {
                id: "t1".to_owned(),
                x: 0.1,
                y: 0.2,
                text: "Баг здесь!".to_owned(),
                color: "#ff6b00".to_owned(),
                font_size: 0.05,
            }],
        };
        let (w, h, out_rgba) = flatten_annotated_image(&jpg, &annotations, None).unwrap();
        assert_eq!((w, h), (320, 160));
        // Inside the dark badge border drawn around (32, 32)
        let badge_idx = ((36 * 320 + 40) * 4) as usize;
        assert!(out_rgba[badge_idx] < 50 || out_rgba[badge_idx] > 200);
    }

    #[test]
    fn highlight_blends_once_hex_utf8_safe_and_negative_rect_clamped() {
        let offscreen = norm_rect_to_px(100, 100, -0.5, 0.0, 0.2, 0.2);
        assert_eq!(offscreen.0, offscreen.2);
        let partial = norm_rect_to_px(100, 100, -0.1, 0.0, 0.4, 0.2);
        assert_eq!(partial, (0, 0, 30, 20));
        assert_eq!(parse_hex_color("красный", 255), Rgba([255, 107, 0, 255]));
        let mut img = RgbaImage::from_pixel(100, 100, Rgba([0, 0, 0, 255]));
        draw_highlight_polyline(
            &mut img,
            &[[0.1, 0.5], [0.9, 0.5]],
            Rgba([255, 0, 0, 95]),
            16,
        );
        let px = img.get_pixel(50, 50).0;
        assert!(
            px[0] > 80 && px[0] < 115,
            "expected translucent red, got {px:?}"
        );
    }

    #[test]
    fn flatten_survives_adversarial_non_finite_and_extreme_annotations() {
        let src_rgba = vec![200u8; 120 * 80 * 4];
        let jpg = encode_rgba_to_jpeg(&src_rgba, 120, 80, 85).unwrap();
        let annotations = AnnotationsV1 {
            schema_version: 1,
            items: vec![
                AnnotationItem::Highlight {
                    id: "h_inf".to_owned(),
                    points: vec![[f64::NAN, 0.5], [1e12, -1e12], [0.2, 0.5]],
                    color: "#ff6b00".to_owned(),
                    stroke_width: f64::INFINITY,
                },
                AnnotationItem::Highlight {
                    id: "h_huge".to_owned(),
                    points: vec![[-1e9, -1e9], [1e9, 1e9]],
                    color: "#ff6b00".to_owned(),
                    stroke_width: 1e12,
                },
                AnnotationItem::Pen {
                    id: "p_huge".to_owned(),
                    points: vec![[-1e10, 0.5], [1e10, 0.5]],
                    color: "#ffffff".to_owned(),
                    stroke_width: 1e9,
                },
                AnnotationItem::Arrow {
                    id: "a_huge".to_owned(),
                    x1: -1e9,
                    y1: -1e9,
                    x2: 1e9,
                    y2: 1e9,
                    color: "#ff0000".to_owned(),
                    stroke_width: 1e9,
                },
                AnnotationItem::Rect {
                    id: "r_nan".to_owned(),
                    x: f64::NAN,
                    y: 0.1,
                    w: 0.5,
                    h: 0.5,
                    color: "#00ff00".to_owned(),
                    stroke_width: 1e6,
                },
                AnnotationItem::Text {
                    id: "t_huge".to_owned(),
                    x: 1e8,
                    y: -1e8,
                    text: "Extreme".to_owned(),
                    color: "#ffffff".to_owned(),
                    font_size: 1e8,
                },
            ],
        };
        let (w, h, out) = flatten_annotated_image(&jpg, &annotations, None).unwrap();
        assert_eq!((w, h), (120, 80));
        assert_eq!(out.len(), 120 * 80 * 4);
    }

    #[test]
    fn redact_runs_before_downscale_so_secret_pixels_never_bleed_outside_border() {
        // 200x200 image: left half [0..100) is bright white secret, right half [100..200) is black.
        let mut src_rgba = vec![0u8; 200 * 200 * 4];
        for y in 0..200 {
            for x in 0..200 {
                let idx = (y * 200 + x) * 4;
                if x < 100 {
                    src_rgba[idx] = 255;
                    src_rgba[idx + 1] = 255;
                    src_rgba[idx + 2] = 255;
                }
                src_rgba[idx + 3] = 255;
            }
        }
        // Encode as lossless PNG so JPEG ringing doesn't pollute the border check.
        let mut png_bytes = Vec::new();
        {
            let img = RgbaImage::from_raw(200, 200, src_rgba).unwrap();
            let mut cursor = Cursor::new(&mut png_bytes);
            img.write_to(&mut cursor, image::ImageFormat::Png).unwrap();
        }
        let annotations = AnnotationsV1 {
            schema_version: 1,
            items: vec![AnnotationItem::Redact {
                id: "r_full".to_owned(),
                x: 0.0,
                y: 0.0,
                w: 0.5,
                h: 1.0,
                style: RedactStyle::Solid,
            }],
        };
        // Downscale 200x200 -> 100x100: redaction MUST happen before Triangle resize so no
        // bright pixels bleed into x=50 (immediately right of the redacted half).
        let (w, h, out) = flatten_annotated_image(&png_bytes, &annotations, Some(100)).unwrap();
        assert_eq!((w, h), (100, 100));
        let border_right = ((50 * 100 + 50) * 4) as usize;
        assert!(
            out[border_right] < 20 && out[border_right + 1] < 20 && out[border_right + 2] < 20,
            "expected no bright bleed past redaction boundary, got {:?}",
            &out[border_right..border_right + 4]
        );
    }

    #[test]
    fn redact_bounds_expand_outward_and_pixelate_mixes_trailing_edge_strips() {
        // Sub-pixel rect expands outward via floor/ceil and never collapses to 0px.
        assert_eq!(
            norm_redact_rect_to_px(100, 100, 0.104, 0.204, 0.002, 0.002),
            (10, 20, 11, 21)
        );
        assert_eq!(
            norm_redact_rect_to_px(100, 100, 0.106, 0.206, 0.098, 0.098),
            (10, 20, 21, 31)
        );

        // 25x25 pixelate region on a 100x100 image (block=12 => 25 % 12 == 1 trailing strip).
        // Put a bright red pixel at the trailing bottom-right corner (24, 24) on a black field.
        let mut img = RgbaImage::from_pixel(100, 100, Rgba([0, 0, 0, 255]));
        img.put_pixel(24, 24, Rgba([255, 0, 0, 255]));
        apply_redact(&mut img, 0.0, 0.0, 0.25, 0.25, RedactStyle::Pixelate);
        let corner = img.get_pixel(24, 24).0;
        assert!(
            corner[0] < 40,
            "trailing 1px corner pixel must be averaged with its block, got {corner:?}"
        );

        // Even a 1x1 Pixelate redaction must not leave the raw pixel intact.
        let mut tiny = RgbaImage::from_pixel(100, 100, Rgba([250, 250, 250, 255]));
        apply_redact(&mut tiny, 0.501, 0.501, 0.001, 0.001, RedactStyle::Pixelate);
        let px = tiny.get_pixel(50, 50).0;
        assert!(
            px[0] < 20,
            "1x1 pixelate must overwrite solidly, got {px:?}"
        );
    }
}
