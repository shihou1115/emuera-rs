use std::{io::Cursor, path::Path};

use emuera_core::EmueraError;
use image::{ImageFormat, Rgba, RgbaImage};

use crate::{ContentStore, MAX_IMAGE_SIZE, Rect, Sprite, canvas::{Canvas, TileStore}};

pub type ColorMatrix = [[f32; 5]; 5];

#[derive(Debug, Clone)]
pub struct GraphicsImage {
    pub id: i32,
    pub epoch: u64,
    pub brush: Option<u32>,
    pub pen: Option<(u32, i32)>,
    pub font: Option<(String, i32)>,
    /// EM+EE GSETFONT 4th argument (FONTSTYLE bits).
    pub font_style: i32,
    /// EM+EE GDASHSTYLE (dash style, dash cap).
    pub dash: (i32, i32),
    pub(crate) canvas: Canvas,
    created: bool,
}

impl GraphicsImage {
    pub fn new(id: i32) -> Self {
        Self::with_epoch(id, 0)
    }

    pub(crate) fn with_epoch(id: i32, epoch: u64) -> Self {
        Self {
            id,
            epoch,
            brush: None,
            pen: None,
            font: None,
            font_style: 0,
            dash: (0, 0),
            canvas: Canvas::new(RgbaImage::new(0, 0)),
            created: false,
        }
    }

    pub fn is_created(&self) -> bool {
        self.created
    }

    /// Mutable pixels of a created image (EM+EE drawing primitives).
    pub fn bitmap_mut(&mut self) -> Option<&mut RgbaImage> {
        self.created.then(|| self.canvas.get_mut())
    }

    pub fn bitmap(&self) -> Option<&RgbaImage> {
        self.created.then(|| self.canvas.get())
    }

    /// `(width, height)` of a created image, without decoding pixels kept as tiles.
    pub fn size(&self) -> Option<(u32, u32)> {
        self.created.then(|| self.canvas.dimensions())
    }

    pub(crate) fn decoded_bytes(&self) -> usize {
        self.canvas.decoded_bytes()
    }

    pub(crate) fn compact(&mut self, tiles: &mut TileStore) {
        self.canvas.compact(tiles);
    }

    pub fn g_create(&mut self, w: i32, h: i32) -> Result<(), EmueraError> {
        if !(1..=MAX_IMAGE_SIZE).contains(&w) || !(1..=MAX_IMAGE_SIZE).contains(&h) {
            return Err(EmueraError::code("Invalid graphics dimensions"));
        }
        self.g_create_from_image(RgbaImage::new(w as u32, h as u32));
        Ok(())
    }

    pub fn g_create_from_image(&mut self, canvas: RgbaImage) {
        self.g_dispose();
        self.created = canvas.width() > 0 && canvas.height() > 0;
        self.canvas = Canvas::new(canvas);
    }

    pub fn g_dispose(&mut self) {
        *self = Self::with_epoch(self.id, self.epoch);
    }

    pub fn g_clear(&mut self, argb: u32) {
        for pixel in self.canvas.get_mut().pixels_mut() {
            *pixel = from_argb(argb);
        }
    }

    pub fn g_set_color(&mut self, argb: u32, x: i32, y: i32) {
        if let Some(pixel) = self.canvas.get_mut().get_pixel_mut_checked(x as u32, y as u32) {
            *pixel = from_argb(argb);
        }
    }

    pub fn g_get_color(&self, x: i32, y: i32) -> u32 {
        self.g_get_color_i64(i64::from(x), i64::from(y))
    }

    pub(crate) fn g_get_color_i64(&self, x: i64, y: i64) -> u32 {
        self.canvas.get_color(x, y)
    }

    pub fn g_fill_rectangle(&mut self, rect: Rect, default_bg_argb: u32) {
        let Some(rect) = rect.intersection(dimensions_rect(self.canvas.dimensions())) else {
            return;
        };
        let source = from_argb(self.brush.unwrap_or(default_bg_argb)).0.map(unit);
        let canvas = self.canvas.get_mut();
        for y in rect.y..rect.y + rect.h {
            for x in rect.x..rect.x + rect.w {
                src_over(canvas.get_pixel_mut(x as u32, y as u32), source);
            }
        }
    }

    pub fn g_draw_g(&mut self, src: &Self, dest: Rect, source: Rect, cm: Option<&ColorMatrix>) {
        if let Some(bitmap) = src.bitmap() {
            self.draw(bitmap, dest, source, cm);
        }
    }

    pub fn g_draw_self(&mut self, dest: Rect, source: Rect, cm: Option<&ColorMatrix>) {
        let bitmap = self.canvas.get().clone();
        self.draw(&bitmap, dest, source, cm);
    }

    pub fn g_draw_sprite(
        &mut self,
        sprite: &mut Sprite,
        content: &ContentStore,
        dest: Rect,
        cm: Option<&ColorMatrix>,
        now_ms: u64,
    ) {
        if let Some((bitmap, dest, source)) = sprite.draw_plan(content, dest, now_ms) {
            self.draw(&bitmap, dest, source, cm);
        }
    }

    pub fn g_draw_g_with_mask(&mut self, src: &Self, mask: &Self, dest_x: i32, dest_y: i32) {
        self.draw_mask(src.canvas.get(), mask.canvas.get(), dest_x, dest_y);
    }

    pub(crate) fn draw_mask(&mut self, src: &RgbaImage, mask: &RgbaImage, x: i32, y: i32) {
        let bounds = Rect::new(x, y, src.width().min(mask.width()) as i32,
            src.height().min(mask.height()) as i32);
        let Some(area) = bounds.intersection(dimensions_rect(self.canvas.dimensions())) else {
            return;
        };
        let canvas = self.canvas.get_mut();
        for dy in area.y..area.y + area.h {
            for dx in area.x..area.x + area.w {
                let sx = (i64::from(dx) - i64::from(x)) as u32;
                let sy = (i64::from(dy) - i64::from(y)) as u32;
                let blue = mask.get_pixel(sx, sy)[2];
                if blue == 0 {
                    continue;
                }
                let m = u32::from(blue) + 1;
                let src = src.get_pixel(sx, sy);
                let dest = canvas.get_pixel_mut(dx as u32, dy as u32);
                for channel in 0..4 {
                    dest[channel] = ((u32::from(src[channel]) * m
                        + u32::from(dest[channel]) * (256 - m)) >> 8) as u8;
                }
            }
        }
    }

    pub fn g_save_png(&self, path: impl AsRef<Path>) -> image::ImageResult<()> {
        self.canvas.get().save_with_format(path, ImageFormat::Png)
    }

    pub(crate) fn draw(&mut self, bitmap: &RgbaImage, dest: Rect, source: Rect, cm: Option<&ColorMatrix>) {
        let (width, height) = self.canvas.dimensions();
        let Some(x_axis) = DrawAxis::new(dest.x, dest.w, source.x, source.w, width, bitmap.width()) else { return };
        let Some(y_axis) = DrawAxis::new(dest.y, dest.h, source.y, source.h, height, bitmap.height()) else { return };
        if dest.w == source.w && dest.h == source.h {
            self.draw_unscaled(bitmap, &x_axis, &y_axis, cm);
        } else {
            self.draw_resampled(bitmap, &x_axis, &y_axis, cm);
        }
    }

    /// Bicubic resampling with premultiplied alpha (GDI+ `HighQualityBicubic`).
    ///
    /// Every destination pixel blends 4x4 source taps. The column taps are worked out once per
    /// destination column and each source pixel the taps read is converted (colour matrix,
    /// premultiplied alpha) once, not once per tap: the blend does the same float operations in
    /// the same order as converting every tap on the spot, so the bytes do not change.
    fn draw_resampled(&mut self, bitmap: &RgbaImage, x_axis: &DrawAxis, y_axis: &DrawAxis, cm: Option<&ColorMatrix>) {
        // Every tap is clamped into `low..=high`, so slots indexed from `low` cover them all.
        let mut column_slot = vec![usize::MAX; (x_axis.high - x_axis.low + 1) as usize];
        let mut used_columns = Vec::new();
        let columns: Vec<Option<[(usize, f32); 4]>> = (x_axis.start..x_axis.end)
            .map(|x| {
                x_axis.sample(x).map(|taps| {
                    taps.map(|(sx, wx)| {
                        let slot = &mut column_slot[(i64::from(sx) - x_axis.low) as usize];
                        if *slot == usize::MAX {
                            *slot = used_columns.len();
                            used_columns.push(sx);
                        }
                        (*slot, wx)
                    })
                })
            })
            .collect();
        let premultiplied_row = |sy: u32| -> Box<[[f32; 4]]> {
            used_columns
                .iter()
                .map(|&sx| {
                    let tap = apply_color_matrix(*bitmap.get_pixel(sx, sy), cm);
                    let a = tap[3];
                    [tap[0] * a, tap[1] * a, tap[2] * a, a]
                })
                .collect()
        };
        let mut rows: Vec<Option<Box<[[f32; 4]]>>> = vec![None; (y_axis.high - y_axis.low + 1) as usize];
        let row_slot = |sy: u32| (i64::from(sy) - y_axis.low) as usize;
        let canvas = self.canvas.get_mut();
        for y in y_axis.start..y_axis.end {
            let Some(ys) = y_axis.sample(y) else { continue };
            for (sy, _) in ys {
                rows[row_slot(sy)].get_or_insert_with(|| premultiplied_row(sy));
            }
            let ys = ys.map(|(sy, wy)| (rows[row_slot(sy)].as_deref().unwrap_or_default(), wy));
            for (x, xs) in (x_axis.start..x_axis.end).zip(&columns) {
                let Some(xs) = xs else { continue };
                let mut premul = [0.0f32; 4];
                for &(row, wy) in &ys {
                    for &(column, wx) in xs {
                        let weight = wx * wy;
                        let tap = row[column];
                        premul[0] += tap[0] * weight;
                        premul[1] += tap[1] * weight;
                        premul[2] += tap[2] * weight;
                        premul[3] += tap[3] * weight;
                    }
                }
                let alpha = premul[3].clamp(0.0, 1.0);
                let rgba = if alpha > 0.0 {
                    [
                        (premul[0] / alpha).clamp(0.0, 1.0),
                        (premul[1] / alpha).clamp(0.0, 1.0),
                        (premul[2] / alpha).clamp(0.0, 1.0),
                        alpha,
                    ]
                } else {
                    [0.0; 4]
                };
                src_over(canvas.get_pixel_mut(x, y), rgba);
            }
        }
    }

    /// [`Self::draw`] at 1:1 scale (almost every sprite and `GDRAWG`). Bicubic sampling then lands
    /// on whole pixels: the centre tap has weight exactly 1 and the other 15 exactly 0, so one
    /// tap gives the same bytes 16x faster. Opaque pixels without a colour matrix are copied
    /// as is (`byte(unit(b)) == b`) and fully transparent ones change nothing.
    fn draw_unscaled(&mut self, bitmap: &RgbaImage, x_axis: &DrawAxis, y_axis: &DrawAxis, cm: Option<&ColorMatrix>) {
        let columns: Vec<Option<u32>> = (x_axis.start..x_axis.end).map(|x| x_axis.unscaled_source(x)).collect();
        let canvas = self.canvas.get_mut();
        for y in y_axis.start..y_axis.end {
            let Some(sy) = y_axis.unscaled_source(y) else { continue };
            for (x, &sx) in (x_axis.start..x_axis.end).zip(&columns) {
                let Some(sx) = sx else { continue };
                let pixel = *bitmap.get_pixel(sx, sy);
                if cm.is_none() {
                    match pixel[3] {
                        0 => continue,
                        255 => {
                            *canvas.get_pixel_mut(x, y) = pixel;
                            continue;
                        }
                        _ => {}
                    }
                }
                let tap = apply_color_matrix(pixel, cm);
                let a = tap[3];
                let alpha = a.clamp(0.0, 1.0);
                let rgba = if alpha > 0.0 {
                    [
                        (tap[0] * a / alpha).clamp(0.0, 1.0),
                        (tap[1] * a / alpha).clamp(0.0, 1.0),
                        (tap[2] * a / alpha).clamp(0.0, 1.0),
                        alpha,
                    ]
                } else {
                    [0.0; 4]
                };
                src_over(canvas.get_pixel_mut(x, y), rgba);
            }
        }
    }
}

fn apply_color_matrix(sample: Rgba<u8>, cm: Option<&ColorMatrix>) -> [f32; 4] {
    let raw = sample.0.map(unit);
    let Some(matrix) = cm else {
        return raw;
    };
    let input = [raw[0], raw[1], raw[2], raw[3], 1.0];
    std::array::from_fn(|out| {
        (0..5).map(|i| input[i] * matrix[i][out]).sum::<f32>().clamp(0.0, 1.0)
    })
}

struct DrawAxis {
    start: u32,
    end: u32,
    dest_origin: f64,
    source_origin: f64,
    ratio: f64,
    low: i64,
    high: i64,
}

impl DrawAxis {
    fn new(dest: i32, dw: i32, source: i32, sw: i32, dest_limit: u32, src_limit: u32) -> Option<Self> {
        if dw == 0 || sw == 0 {
            return None;
        }
        let (d0, d1) = extent(dest, dw);
        let (s0, s1) = extent(source, sw);
        let low = s0.max(0);
        let high = s1.min(i64::from(src_limit)) - 1;
        (low <= high).then_some(Self {
            start: d0.clamp(0, i64::from(dest_limit)) as u32,
            end: d1.clamp(0, i64::from(dest_limit)) as u32,
            dest_origin: f64::from(dest),
            source_origin: f64::from(source),
            ratio: f64::from(sw) / f64::from(dw),
            low,
            high,
        })
    }

    /// Source pixel for `pixel` when source and destination sizes are equal (see `draw_unscaled`);
    /// `None` exactly where [`Self::sample`] would return `None`.
    fn unscaled_source(&self, pixel: u32) -> Option<u32> {
        let center = self.source_origin + (f64::from(pixel) + 0.5 - self.dest_origin) * self.ratio;
        if center < self.low as f64 || center > (self.high + 1) as f64 {
            return None;
        }
        Some(((center - 0.5).floor() as i64).clamp(self.low, self.high) as u32)
    }

    fn sample(&self, pixel: u32) -> Option<[(u32, f32); 4]> {
        let center = self.source_origin + (f64::from(pixel) + 0.5 - self.dest_origin) * self.ratio;
        if center < self.low as f64 || center > (self.high + 1) as f64 {
            return None;
        }
        let point = center - 0.5;
        let first = point.floor() as i64 - 1;
        Some(std::array::from_fn(|i| {
            let tap = first + i as i64;
            (tap.clamp(self.low, self.high) as u32, cubic((point - tap as f64).abs()) as f32)
        }))
    }
}

fn extent(origin: i32, size: i32) -> (i64, i64) {
    let start = i64::from(origin);
    let end = start + i64::from(size);
    (start.min(end), start.max(end))
}

fn cubic(x: f64) -> f64 {
    if x <= 1.0 {
        ((1.5 * x - 2.5) * x) * x + 1.0
    } else {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    }
}

fn unit(byte: u8) -> f32 {
    f32::from(byte) / 255.0
}

fn byte(value: f32) -> u8 {
    (value * 255.0).round() as u8
}

fn src_over(dest: &mut Rgba<u8>, src: [f32; 4]) {
    if src[3] <= 0.0 {
        return;
    }
    let retained = unit(dest[3]) * (1.0 - src[3]);
    let alpha = src[3] + retained;
    for i in 0..3 {
        dest[i] = byte((src[i] * src[3] + unit(dest[i]) * retained) / alpha);
    }
    dest[3] = byte(alpha);
}

fn from_argb(argb: u32) -> Rgba<u8> {
    let [a, r, g, b] = argb.to_be_bytes();
    Rgba([r, g, b, a])
}

pub(crate) fn get_color(bitmap: &RgbaImage, x: i64, y: i64) -> u32 {
    let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
        return 0;
    };
    bitmap.get_pixel_checked(x, y).map_or(0, |p| {
        let [r, g, b, a] = p.0;
        u32::from_be_bytes([a, r, g, b])
    })
}

fn dimensions_rect((width, height): (u32, u32)) -> Rect {
    Rect::new(0, 0, width as i32, height as i32)
}

pub fn load_image_from_path(path: impl AsRef<Path>) -> image::ImageResult<RgbaImage> {
    image::ImageReader::open(path)?.with_guessed_format()?.decode().map(|image| image.to_rgba8())
}

/// Decodes raster image bytes from memory (guessing PNG/WebP/JPEG/BMP/GIF from headers).
pub fn load_image_from_memory(bytes: &[u8]) -> image::ImageResult<RgbaImage> {
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .decode()
        .map(|image| image.to_rgba8())
}

/// Reads `(width, height)` from encoded image bytes without decoding full pixels.
pub fn probe_image_dimensions_from_memory(bytes: &[u8]) -> Option<(u32, u32)> {
    image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

pub(crate) fn png(bitmap: &RgbaImage) -> Option<Vec<u8>> {
    let mut output = Cursor::new(Vec::new());
    bitmap.write_to(&mut output, ImageFormat::Png).ok()?;
    Some(output.into_inner())
}

#[cfg(test)]
mod draw_tests {
    use super::*;

    fn noise(w: u32, h: u32, seed: u32) -> RgbaImage {
        let mut state = seed.wrapping_mul(2654435761).max(1);
        RgbaImage::from_fn(w, h, |_, _| {
            let mut next = || { state ^= state << 13; state ^= state >> 17; state ^= state << 5; state };
            let alpha = match next() % 4 { 0 => 0, 1 => 255, _ => (next() % 256) as u8 };
            Rgba([next() as u8, next() as u8, next() as u8, alpha])
        })
    }

    #[test]
    fn opaque_bytes_round_trip() {
        for b in 0..=255u8 {
            assert_eq!(byte(unit(b)), b);
        }
    }

    /// What `draw_resampled` did before it cached the converted taps: converts each tap on the spot.
    fn resample_tap_by_tap(image: &mut GraphicsImage, bitmap: &RgbaImage, x_axis: &DrawAxis, y_axis: &DrawAxis, cm: Option<&ColorMatrix>) {
        let canvas = image.canvas.get_mut();
        for y in y_axis.start..y_axis.end {
            let Some(ys) = y_axis.sample(y) else { continue };
            for x in x_axis.start..x_axis.end {
                let Some(xs) = x_axis.sample(x) else { continue };
                let mut premul = [0.0f32; 4];
                for (sy, wy) in ys {
                    for (sx, wx) in xs {
                        let weight = wx * wy;
                        let tap = apply_color_matrix(*bitmap.get_pixel(sx, sy), cm);
                        let a = tap[3];
                        premul[0] += tap[0] * a * weight;
                        premul[1] += tap[1] * a * weight;
                        premul[2] += tap[2] * a * weight;
                        premul[3] += a * weight;
                    }
                }
                let alpha = premul[3].clamp(0.0, 1.0);
                let rgba = if alpha > 0.0 {
                    [
                        (premul[0] / alpha).clamp(0.0, 1.0),
                        (premul[1] / alpha).clamp(0.0, 1.0),
                        (premul[2] / alpha).clamp(0.0, 1.0),
                        alpha,
                    ]
                } else {
                    [0.0; 4]
                };
                src_over(canvas.get_pixel_mut(x, y), rgba);
            }
        }
    }

    fn tint() -> ColorMatrix {
        [
            [0.5, 0.1, 0.0, 0.0, 0.0],
            [0.2, 0.7, 0.1, 0.0, 0.0],
            [0.0, 0.3, 0.9, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.6, 0.0],
            [0.05, 0.0, 0.1, 0.0, 1.0],
        ]
    }

    #[test]
    fn cached_taps_resample_bit_for_bit_like_tap_by_tap() {
        let tint = tint();
        let cases = [
            (Rect::new(2, 3, 30, 25), Rect::new(1, 2, 20, 15)),     // enlarged
            (Rect::new(4, 1, 13, 9), Rect::new(0, 0, 32, 28)),      // shrunk
            (Rect::new(-7, -4, 50, 11), Rect::new(3, 5, 17, 19)),   // stretched one way, squeezed the other
            (Rect::new(30, 2, -24, 20), Rect::new(2, 1, 25, 22)),   // mirrored
            (Rect::new(5, 5, 40, 40), Rect::new(-6, -3, 30, 30)),   // source partly outside
            (Rect::new(20, 18, 30, 30), Rect::new(4, 4, 20, 20)),   // clipped by the canvas
        ];
        for (seed, (dest, source)) in cases.into_iter().enumerate() {
            let src = noise(32, 28, seed as u32 + 1);
            for cm in [None, Some(&tint)] {
                let base = noise(36, 30, seed as u32 + 100);
                let mut cached = GraphicsImage::new(0);
                cached.g_create_from_image(base.clone());
                let mut tap_by_tap = GraphicsImage::new(0);
                tap_by_tap.g_create_from_image(base);
                cached.draw(&src, dest, source, cm);
                let x_axis = DrawAxis::new(dest.x, dest.w, source.x, source.w, 36, 32).unwrap();
                let y_axis = DrawAxis::new(dest.y, dest.h, source.y, source.h, 30, 28).unwrap();
                resample_tap_by_tap(&mut tap_by_tap, &src, &x_axis, &y_axis, cm);
                assert!(cached.canvas == tap_by_tap.canvas, "case {seed} cm={}", cm.is_some());
            }
        }
    }

    #[test]
    fn unscaled_fast_path_matches_bicubic_resampling_bit_for_bit() {
        let tint = tint();
        let cases = [
            (Rect::new(3, 2, 20, 15), Rect::new(1, 4, 20, 15)),
            (Rect::new(-5, -3, 30, 30), Rect::new(0, 0, 30, 30)),
            (Rect::new(10, 10, 40, 40), Rect::new(-6, -2, 40, 40)), // source partly outside
            (Rect::new(25, 25, 16, 12), Rect::new(8, 8, 16, 12)),   // clipped by the canvas
        ];
        for (seed, (dest, source)) in cases.into_iter().enumerate() {
            let src = noise(32, 28, seed as u32 + 1);
            for cm in [None, Some(&tint)] {
                let base = noise(36, 30, seed as u32 + 100);
                let mut fast = GraphicsImage::new(0);
                fast.g_create_from_image(base.clone());
                let mut slow = GraphicsImage::new(0);
                slow.g_create_from_image(base);
                fast.draw(&src, dest, source, cm);
                let x_axis = DrawAxis::new(dest.x, dest.w, source.x, source.w, 36, 32).unwrap();
                let y_axis = DrawAxis::new(dest.y, dest.h, source.y, source.h, 30, 28).unwrap();
                resample_tap_by_tap(&mut slow, &src, &x_axis, &y_axis, cm);
                assert!(fast.canvas == slow.canvas, "case {seed} cm={}", cm.is_some());
            }
        }
    }
}
