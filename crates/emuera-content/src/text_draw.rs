// crates/emuera-content/src/text_draw.rs

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ab_glyph::{point, Font as _, FontVec, GlyphId, PxScale, ScaleFont};
use image::{Rgba, RgbaImage};

/// Font style bits (Emuera FONTSTYLE): 1 bold, 2 italic, 4 strikeout, 8 underline.
pub const STYLE_BOLD: i32 = 1;
pub const STYLE_ITALIC: i32 = 2;
pub const STYLE_STRIKEOUT: i32 = 4;
pub const STYLE_UNDERLINE: i32 = 8;

/// Fallback family names tried in order when a requested family cannot be resolved.
const FALLBACK_FAMILIES: &[&str] = &[
    "MS Gothic",
    "\u{FF2D}\u{30B9} \u{30B4}\u{30B7}\u{30C3}\u{30AF}", // ＭＳ ゴシック
    "Meiryo",
    "Yu Gothic",
    // Japanese fonts common on Linux, ahead of the Latin-only ones below.
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "Source Han Sans JP",
    "IPAexGothic",
    "IPAGothic",
    "VL Gothic",
    "TakaoGothic",
    "Droid Sans Fallback",
    "Arial",
    "DejaVu Sans",
];

/// A store of font files that can resolve family names to loaded fonts.
#[derive(Default)]
pub struct FontStore {
    font_dir: Option<PathBuf>,
    index: Option<FontIndex>,
    cache: HashMap<(PathBuf, u32), Arc<FontVec>>,
}

impl FontStore {
    /// Create a new font store. `font_dir` is the game's `font/` folder (EM+EE loads
    /// *.ttf / *.otf / *.ttc from it first). Pass `None` to skip the game font directory.
    pub fn new(font_dir: Option<PathBuf>) -> Self {
        Self {
            font_dir,
            index: None,
            cache: HashMap::new(),
        }
    }

    /// Resolve a family name (case-insensitive; full-width/half-width as given) to a loaded font.
    ///
    /// Search order: fonts in `font_dir`, then the system font folder (`%WINDIR%\Fonts`, default
    /// `C:\Windows\Fonts`; on non-Windows `/usr/share/fonts` recursively), matching the family name
    /// (name id 1) or full name (name id 4) of every face (TTC collections: every face index, use
    /// `ttf_parser::fonts_in_collection`). If nothing matches, fall back to the first of
    /// `FALLBACK_FAMILIES` (Windows Japanese fonts, Linux Japanese fonts, then Arial / DejaVu Sans) that resolves,
    /// then any font found. The name index is built lazily once (scan files, parse only the name
    /// table), and loaded fonts are cached by (path, face index) in `Arc<FontVec>`. Returns None
    /// only when no font file exists at all.
    pub fn resolve(&mut self, family: &str) -> Option<Arc<FontVec>> {
        if self.index.is_none() {
            self.index = Some(FontIndex::build(self.font_dir.as_deref()));
        }

        let key = normalize(family);
        let candidates: Vec<(PathBuf, u32)> = {
            let index_ref = self.index.as_ref()?;
            let mut list = Vec::new();
            if let Some(entries) = index_ref.by_name.get(&key) {
                for entry in entries {
                    list.push((entry.path.clone(), entry.face_index));
                }
            }
            for fb in FALLBACK_FAMILIES {
                let fb_key = normalize(fb);
                if let Some(entries) = index_ref.by_name.get(&fb_key) {
                    for entry in entries {
                        list.push((entry.path.clone(), entry.face_index));
                    }
                }
            }
            list
        };

        for (path, face_index) in candidates {
            if let Some(font) = self.load_font(&path, face_index) {
                return Some(font);
            }
        }

        // Last resort: try any font found in the index.
        let any_candidates: Vec<(PathBuf, u32)> = self
            .index
            .as_ref()?
            .by_name
            .values()
            .flat_map(|entries| entries.iter().map(|e| (e.path.clone(), e.face_index)))
            .collect();
        for (path, face_index) in any_candidates {
            if let Some(font) = self.load_font(&path, face_index) {
                return Some(font);
            }
        }

        None
    }

    fn load_font(&mut self, path: &Path, face_index: u32) -> Option<Arc<FontVec>> {
        let key = (path.to_path_buf(), face_index);
        if let Some(font) = self.cache.get(&key) {
            return Some(Arc::clone(font));
        }

        let data = std::fs::read(path).ok()?;
        
        // ab_glyph FontVec supports loading specific indices from collections via try_from_vec_and_index
        let font_vec = match FontVec::try_from_vec_and_index(data, face_index) {
            Ok(fv) => fv,
            Err(_) => return None,
        };

        let arc = Arc::new(font_vec);
        self.cache.insert(key, Arc::clone(&arc));
        Some(arc)
    }
}

struct FontEntry {
    path: PathBuf,
    face_index: u32,
}

struct FontIndex {
    by_name: HashMap<String, Vec<FontEntry>>,
}

impl FontIndex {
    fn build(font_dir: Option<&Path>) -> Self {
        let mut by_name: HashMap<String, Vec<FontEntry>> = HashMap::new();

        // Collect font files: game dir first, then system dirs.
        let mut paths: Vec<PathBuf> = Vec::new();

        if let Some(dir) = font_dir {
            collect_font_files(dir, &mut paths);
        }

        // System font directories.
        #[cfg(target_os = "windows")]
        {
            if let Ok(windir) = std::env::var("WINDIR") {
                let fonts_dir = PathBuf::from(windir).join("Fonts");
                collect_font_files(&fonts_dir, &mut paths);
            } else {
                collect_font_files(Path::new(r"C:\Windows\Fonts"), &mut paths);
            }
        }

        #[cfg(not(target_os = "windows"))]
        {
            let mut visited_dirs = std::collections::HashSet::new();
            collect_font_files_recursive(Path::new("/usr/share/fonts"), &mut visited_dirs, &mut paths);
            // Also check common alternative locations.
            collect_font_files_recursive(Path::new("/usr/local/share/fonts"), &mut visited_dirs, &mut paths);
            if let Some(home) = std::env::var_os("HOME") {
                let user_fonts = PathBuf::from(home).join(".local/share/fonts");
                collect_font_files_recursive(&user_fonts, &mut visited_dirs, &mut paths);
            }
        }

        // Deduplicate by canonical path.
        let mut seen: Vec<PathBuf> = Vec::new();
        paths.retain(|p| {
            let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
            if seen.contains(&canon) {
                false
            } else {
                seen.push(canon);
                true
            }
        });

        for path in &paths {
            index_font_file(path, &mut by_name);
        }

        Self { by_name }
    }
}

fn collect_font_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && is_font_path(&path) {
            out.push(path);
        }
    }
}

#[cfg(not(windows))]
fn collect_font_files_recursive(
    dir: &Path,
    visited: &mut std::collections::HashSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) {
    let Ok(canonical) = std::fs::canonicalize(dir) else {
        return;
    };
    if !visited.insert(canonical) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_font_files_recursive(&path, visited, out);
        } else if path.is_file() && is_font_path(&path) {
            out.push(path);
        }
    }
}

fn is_font_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        let ext = ext.to_ascii_lowercase();
        ext == "ttf" || ext == "otf" || ext == "ttc" || ext == "otc"
    })
}

fn index_font_file(path: &Path, by_name: &mut HashMap<String, Vec<FontEntry>>) {
    let Ok(data) = std::fs::read(path) else {
        return;
    };

    // Determine number of faces.
    let face_count = if is_collection_path(path) {
        ttf_parser::fonts_in_collection(&data).unwrap_or(1)
    } else {
        1
    };

    for face_idx in 0..face_count {
        let Ok(face) = ttf_parser::Face::parse(&data, face_idx) else {
            continue;
        };

        let mut names: Vec<String> = Vec::new();

        // Name ID 1: Font Family name.
        for record in face.names() {
            if (record.name_id == ttf_parser::name_id::FAMILY || record.name_id == ttf_parser::name_id::FULL_NAME)
                && let Some(s) = record.to_string() {
                    names.push(s);
                }
        }

        // Also try PostScript name (ID 6) as an alias.
        for record in face.names() {
            if record.name_id == ttf_parser::name_id::POST_SCRIPT_NAME
                && let Some(s) = record.to_string() {
                    names.push(s);
                }
        }

        for name in names {
            let key = normalize(&name);
            by_name.entry(key).or_default().push(FontEntry {
                path: path.to_path_buf(),
                face_index: face_idx,
            });
        }
    }
}

fn is_collection_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        let ext = ext.to_ascii_lowercase();
        ext == "ttc" || ext == "otc"
    })
}

fn normalize(s: &str) -> String {
    s.to_lowercase().trim().to_string()
}

// ---------------------------------------------------------------------------
// Private helpers for color and blending
// ---------------------------------------------------------------------------

fn from_argb(argb: u32) -> Rgba<u8> {
    let [a, r, g, b] = argb.to_be_bytes();
    Rgba([r, g, b, a])
}

fn unit(byte: u8) -> f32 {
    f32::from(byte) / 255.0
}

fn byte(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Source-over blend of `src` onto `dest`. Both are straight (non-premultiplied) RGBA in [0,1].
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

fn src_over_pixel(img: &mut RgbaImage, x: u32, y: u32, color: [f32; 4]) {
    if let Some(px) = img.get_pixel_mut_checked(x, y) {
        src_over(px, color);
    }
}

// ---------------------------------------------------------------------------
// measure_text
// ---------------------------------------------------------------------------

/// Width and height in pixels of `text` drawn at `size_px` with `style`:
/// width = sum of horizontal advances + kerning (+1 px per glyph when bold), height = ceil(ascent - descent) of the scaled font.
/// Text containing '\n' is measured per line: width = max line width, height = line height * line count.
pub fn measure_text(font: &FontVec, text: &str, size_px: f32, style: i32) -> (i32, i32) {
    if text.is_empty() || !size_px.is_finite() || size_px <= 0.0 {
        let lh = line_height(font, size_px);
        return (0, lh.max(1));
    }

    let scale_font = font.as_scaled(PxScale::from(size_px));
    
    // In ab_glyph, height() returns ascent - descent.
    // The original code calculated line_h as ceil(ascent - descent).
    // sf.height() does exactly this.
    let line_h = (scale_font.height().ceil() as i32).max(1);

    let bold = (style & STYLE_BOLD) != 0;

    let mut max_w: f32 = 0.0;
    let mut line_count: i32 = 0;

    for line in text.split('\n') {
        let w = measure_line(font, &scale_font, line, bold);
        if w > max_w {
            max_w = w;
        }
        line_count = line_count.saturating_add(1);
    }

    let width = max_w.ceil() as i32;
    let height = line_h.saturating_mul(line_count.max(1));
    (width.max(0), height.max(1))
}

fn measure_line(_font: &FontVec, sf: &ab_glyph::PxScaleFont<&FontVec>, text: &str, bold: bool) -> f32 {
    let mut x = 0.0f32;
    let mut prev_glyph_id: Option<GlyphId> = None;

    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            continue;
        }
        
        // Get glyph ID
        let gid = sf.glyph_id(ch);
        
        // Kerning between consecutive glyphs.
        if let Some(prev) = prev_glyph_id {
            x += sf.kern(prev, gid);
        }
        prev_glyph_id = Some(gid);

        // Horizontal advance
        x += sf.h_advance(gid);

        if bold {
            x += 1.0;
        }
    }

    x
}

fn line_height(font: &FontVec, size_px: f32) -> i32 {
    if !size_px.is_finite() || size_px <= 0.0 {
        return 1;
    }
    let sf = font.as_scaled(PxScale::from(size_px));
    (sf.height().ceil() as i32).max(1)
}

// ---------------------------------------------------------------------------
// draw_text
// ---------------------------------------------------------------------------

/// Draws `text` with its top-left corner at (x, y) (baseline = y + ascent), alpha-blending coverage * color alpha
/// onto `img` (source-over, clip to image bounds). Bold: draw each glyph twice, the second shifted +1 px in x.
/// Italic: shear outline coverage horizontally by 0.2 * (ascent - glyph_y) (approximation is fine).
/// Underline at baseline + 1 px, strikeout at baseline - ascent/3, both 1 px (or size/16 rounded, min 1) thick, spanning the text width.
/// Supports '\n' (next line at y + line height).
#[allow(clippy::too_many_arguments)]
pub fn draw_text(
    img: &mut RgbaImage,
    font: &FontVec,
    text: &str,
    x: i32,
    y: i32,
    size_px: f32,
    style: i32,
    argb: u32,
) {
    if text.is_empty() || !size_px.is_finite() || size_px <= 0.0 {
        return;
    }

    let color = from_argb(argb);
    let sf = font.as_scaled(PxScale::from(size_px));
    
    // Ascent is positive, Descent is negative in ab_glyph ScaleFont
    let ascent = sf.ascent();
    let line_h = (sf.height().ceil() as i32).max(1);

    let bold = (style & STYLE_BOLD) != 0;
    let italic = (style & STYLE_ITALIC) != 0;
    let underline = (style & STYLE_UNDERLINE) != 0;
    let strikeout = (style & STYLE_STRIKEOUT) != 0;

    let stroke_w = ((size_px / 16.0).round() as i32).max(1);

    let mut cursor_y = y;

    for line in text.split('\n') {
        draw_text_line(
            img, font, &sf, line, x, cursor_y, ascent, bold, italic, underline, strikeout,
            stroke_w, color, size_px,
        );
        cursor_y = cursor_y.saturating_add(line_h);
    }
}

/// Largest outline radius (pixels) honoured for `GDRAWTEXT` pen strokes.
const MAX_OUTLINE_RADIUS: i32 = 16;

/// Like [`draw_text`], but when `outline` is `Some((argb, pen_width))` with `pen_width > 0` first strokes the text
/// with the `GSETPEN` colour: the glyph coverage is dilated by `ceil(pen_width / 2)` pixels (disc) and drawn in the
/// pen colour, then the normal fill is drawn on top. `None` or a non-positive width is exactly [`draw_text`].
#[allow(clippy::too_many_arguments)]
pub fn draw_text_outlined(
    img: &mut RgbaImage,
    font: &FontVec,
    text: &str,
    x: i32,
    y: i32,
    size_px: f32,
    style: i32,
    argb: u32,
    outline: Option<(u32, i64)>,
) {
    if let Some((pen_argb, width)) = outline.filter(|&(_, w)| w > 0)
        && !text.is_empty()
        && size_px.is_finite()
        && size_px > 0.0
    {
            let radius = (((width as f64) / 2.0).ceil() as i32).clamp(1, MAX_OUTLINE_RADIUS);
            let mut mask = RgbaImage::new(img.width(), img.height());
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx * dx + dy * dy <= radius * radius
                        && let (Some(ox), Some(oy)) = (x.checked_add(dx), y.checked_add(dy))
                    {
                        draw_text(&mut mask, font, text, ox, oy, size_px, style, 0xffff_ffff);
                    }
                }
            }
            let pen = from_argb(pen_argb);
            let pen_f = [unit(pen[0]), unit(pen[1]), unit(pen[2]), unit(pen[3])];
            for (px, py, m) in mask.enumerate_pixels() {
                if m[3] > 0 {
                    let alpha = unit(m[3]) * pen_f[3];
                    if alpha > 0.0 {
                        src_over_pixel(img, px, py, [pen_f[0], pen_f[1], pen_f[2], alpha]);
                    }
                }
        }
    }
    draw_text(img, font, text, x, y, size_px, style, argb);
}
#[allow(clippy::too_many_arguments)]
fn draw_text_line(
    img: &mut RgbaImage,
    font: &FontVec,
    sf: &ab_glyph::PxScaleFont<&FontVec>,
    text: &str,
    x: i32,
    y: i32,
    ascent: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    strikeout: bool,
    stroke_w: i32,
    color: Rgba<u8>,
    size_px: f32,
) {
    let baseline = y as f32 + ascent;
    let mut pen_x = x as f32;
    let mut prev_glyph_id: Option<GlyphId> = None;

    // First pass: draw glyphs.
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            continue;
        }
        
        let gid = sf.glyph_id(ch);

        if let Some(prev) = prev_glyph_id {
            pen_x += sf.kern(prev, gid);
        }
        prev_glyph_id = Some(gid);

        let advance = sf.h_advance(gid);

        // Draw the glyph outline.
        draw_glyph(img, font, gid, size_px, pen_x, baseline, italic, color);

        if bold {
            draw_glyph(img, font, gid, size_px, pen_x + 1.0, baseline, italic, color);
        }

        pen_x += advance;
        if bold {
            pen_x += 1.0;
        }
    }

    let text_width = (pen_x - x as f32).max(0.0) as i32;

    // Underline: at baseline + 1 px, spanning text width.
    if underline && text_width > 0 {
        let uy = (baseline + 1.0) as i32;
        fill_rect(img, x, uy, text_width, stroke_w, color);
    }

    // Strikeout: at baseline - ascent/3, spanning text width.
    if strikeout && text_width > 0 {
        let sy = (baseline - ascent / 3.0) as i32;
        fill_rect(img, x, sy, text_width, stroke_w, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_glyph(
    img: &mut RgbaImage,
    font: &FontVec,
    gid: GlyphId,
    size_px: f32,
    pen_x: f32,
    baseline: f32,
    italic: bool,
    color: Rgba<u8>,
) {
    // Construct the glyph with position and scale
    let g = gid.with_scale_and_position(PxScale::from(size_px), point(pen_x, baseline));

    let outline = match font.outline_glyph(g) {
        Some(o) => o,
        None => return,
    };

    let px_bounds = outline.px_bounds();
    
    // The draw callback provides coordinates relative to px_bounds.min.
    // We need to calculate the absolute position on the image.
    let min_x = px_bounds.min.x as i64;
    let min_y = px_bounds.min.y as i64;
    let img_w = i64::from(img.width());
    let img_h = i64::from(img.height());

    let color_f = [unit(color[0]), unit(color[1]), unit(color[2]), unit(color[3])];

    outline.draw(|gx, gy, coverage| {
        if coverage <= 0.0 {
            return;
        }
        
        // Absolute coordinates on the image
        let mut dx = min_x.saturating_add(i64::from(gx));
        let dy = min_y.saturating_add(i64::from(gy));

        if italic {
            // Shear: shift x by 0.2 * (baseline - actual_y).
            // baseline is the y coordinate of the text baseline in image space.
            // dy is the current pixel's y coordinate in image space.
            let dist_above_baseline = baseline - (dy as f32);
            if dist_above_baseline > 0.0 {
                dx = dx.saturating_add((0.2 * dist_above_baseline).round() as i64);
            }
        }

        let alpha = coverage * color_f[3];
        if alpha <= 0.0 {
            return;
        }
        let src = [color_f[0], color_f[1], color_f[2], alpha];
        
        if dx >= 0 && dx < img_w && dy >= 0 && dy < img_h {
            src_over_pixel(img, dx as u32, dy as u32, src);
        }
    });
}

fn fill_rect(img: &mut RgbaImage, x: i32, y: i32, w: i32, h: i32, color: Rgba<u8>) {
    if w <= 0 || h <= 0 || img.width() == 0 || img.height() == 0 {
        return;
    }
    let start_x = i64::from(x).max(0);
    let end_x = (i64::from(x) + i64::from(w)).min(i64::from(img.width()));
    let start_y = i64::from(y).max(0);
    let end_y = (i64::from(y) + i64::from(h)).min(i64::from(img.height()));
    if start_x >= end_x || start_y >= end_y {
        return;
    }
    let src = [unit(color[0]), unit(color[1]), unit(color[2]), unit(color[3])];
    for py in start_y..end_y {
        for px in start_x..end_x {
            src_over_pixel(img, px as u32, py as u32, src);
        }
    }
}

// ---------------------------------------------------------------------------
// draw_line
// ---------------------------------------------------------------------------

/// Line from (x0, y0) to (x1, y1), `width` px thick (min 1), alpha-blended.
/// dash_style: 0 solid, 1 dash (3w on, 1w off), 2 dot (1w on, 1w off), 3 dash-dot (3,1,1,1), 4 dash-dot-dot (3,1,1,1,1,1) — lengths in multiples of the width.
/// dash_cap: 0 flat, 2 round (round ends on each dash), 3 triangle; other values behave as 0.
/// Implement by stepping along the line in 0.5 px increments and stamping a filled disc/square of diameter `width` for "on" segments.
#[allow(clippy::too_many_arguments)]
pub fn draw_line(
    img: &mut RgbaImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    argb: u32,
    width: i32,
    dash_style: i32,
    dash_cap: i32,
) {
    let w = width.max(1);
    let color = from_argb(argb);
    let src = [unit(color[0]), unit(color[1]), unit(color[2]), unit(color[3])];

    if src[3] <= 0.0 || img.width() == 0 || img.height() == 0 {
        return;
    }

    let dx = f64::from(x1) - f64::from(x0);
    let dy = f64::from(y1) - f64::from(y0);
    let length = (dx * dx + dy * dy).sqrt();

    if length < 0.5 {
        // Just stamp a single point/disc at the start.
        stamp_disc(img, x0 as f64, y0 as f64, w, src);
        return;
    }

    // Dash pattern: sequence of (on_len, off_len) in multiples of width.
    let dash_pattern: &[(i32, i32)] = match dash_style {
        1 => &[(3, 1)],                 // dash
        2 => &[(1, 1)],                 // dot
        3 => &[(3, 1), (1, 1)],         // dash-dot
        4 => &[(3, 1), (1, 1), (1, 1)], // dash-dot-dot
        _ => &[(1, 0)],                 // solid
    };
    let unit_len = f64::from(w);
    let period: f64 = dash_pattern.iter().map(|(on, off)| f64::from(on + off)).sum::<f64>() * unit_len;
    let is_on = |t: f64| -> bool {
        if dash_pattern.len() == 1 && dash_pattern[0].1 == 0 {
            return true;
        }
        let mut rem = t.rem_euclid(period);
        for &(on_len, off_len) in dash_pattern {
            let on = f64::from(on_len) * unit_len;
            if rem < on {
                return true;
            }
            rem -= on;
            let off = f64::from(off_len) * unit_len;
            if rem < off {
                return false;
            }
            rem -= off;
        }
        false
    };
    let half = f64::from(w) / 2.0;
    let (ux, uy) = (dx / length, dy / length);
    let (fx0, fy0) = (f64::from(x0), f64::from(y0));
    let pad = (half.ceil() as i64).saturating_add(1);
    let start_x = (i64::from(x0.min(x1)) - pad).max(0);
    let end_x = (i64::from(x0.max(x1)) + pad).min(i64::from(img.width()) - 1);
    let start_y = (i64::from(y0.min(y1)) - pad).max(0);
    let end_y = (i64::from(y0.max(y1)) + pad).min(i64::from(img.height()) - 1);
    if start_x > end_x || start_y > end_y {
        return;
    }
    // Each pixel is tested once (no overdraw), so translucent pens keep their alpha.
    for py in start_y..=end_y {
        for px in start_x..=end_x {
            let (rx, ry) = (px as f64 - fx0, py as f64 - fy0);
            let t = rx * ux + ry * uy; // distance along the line
            let d = (rx * uy - ry * ux).abs(); // distance from the line
            if d > half {
                continue;
            }
            let inside = if (0.0..=length).contains(&t) {
                // Within the segment: respect the dash pattern; caps extend dash ends.
                is_on(t)
                    || (dash_style != 0
                        && match dash_cap {
                            2 => {
                                let ext = (half * half - d * d).max(0.0).sqrt();
                                (t - ext >= 0.0 && is_on(t - ext))
                                    || (t + ext <= length && is_on(t + ext))
                            }
                            3 => {
                                let ext = (half - d).max(0.0);
                                (t - ext >= 0.0 && is_on(t - ext))
                                    || (t + ext <= length && is_on(t + ext))
                            }
                            _ => false,
                        })
            } else {
                // Beyond the endpoints only round / triangle caps paint.
                let over = if t < 0.0 { -t } else { t - length };
                match dash_cap {
                    2 => over * over + d * d <= half * half,
                    3 => over + d <= half,
                    _ => false,
                }
            };
            if inside {
                src_over_pixel(img, px as u32, py as u32, src);
            }
        }
    }
}

fn stamp_disc(img: &mut RgbaImage, cx: f64, cy: f64, diameter: i32, color: [f32; 4]) {
    if img.width() == 0 || img.height() == 0 {
        return;
    }
    let r = f64::from(diameter.max(1)) / 2.0;
    let start_x = ((cx - r).floor() as i64).max(0);
    let end_x = ((cx + r).ceil() as i64).min(i64::from(img.width()) - 1);
    let start_y = ((cy - r).floor() as i64).max(0);
    let end_y = ((cy + r).ceil() as i64).min(i64::from(img.height()) - 1);
    if start_x > end_x || start_y > end_y {
        return;
    }

    let r2 = r * r;
    for y in start_y..=end_y {
        for x in start_x..=end_x {
            let dx = (x as f64) - cx;
            let dy = (y as f64) - cy;
            if dx * dx + dy * dy <= r2 {
                src_over_pixel(img, x as u32, y as u32, color);
            }
        }
    }
}

/// Draws `src` rotated clockwise by `angle_deg` around its own centre so that the centre lands on (cx, cy) of `dst`.
/// Inverse-map every destination pixel inside the rotated bounding box, bilinear sample, source-over blend.
pub fn draw_rotated(dst: &mut RgbaImage, src: &RgbaImage, angle_deg: f64, cx: f64, cy: f64) {
    let sw = src.width() as f64;
    let sh = src.height() as f64;

    if sw <= 0.0 || sh <= 0.0 {
        return;
    }

    // Source centre in source coordinates.
    let scx = sw / 2.0;
    let scy = sh / 2.0;

    // Rotation matrix (clockwise by angle_deg).
    let rad = angle_deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();

    // For inverse mapping: given a destination pixel (dx, dy), compute the corresponding source pixel.
    // The transformation is: dst_point = R * (src_point - src_center) + (cx, cy)
    // So: src_point = R^-1 * (dst_point - (cx, cy)) + src_center
    // R^-1 for clockwise rotation by theta is counter-clockwise by theta: [[cos, sin], [-sin, cos]]

    // Compute the bounding box of the rotated source in destination coordinates.
    let corners = [
        (0.0, 0.0),
        (sw, 0.0),
        (sw, sh),
        (0.0, sh),
    ];

    let mut min_dx = f64::INFINITY;
    let mut max_dx = f64::NEG_INFINITY;
    let mut min_dy = f64::INFINITY;
    let mut max_dy = f64::NEG_INFINITY;

    for &(sx, sy) in &corners {
        // Forward transform: dst = R * (src - sc) + (cx, cy)
        let rx = sx - scx;
        let ry = sy - scy;
        let dx = cos_a * rx - sin_a * ry + cx;
        let dy = sin_a * rx + cos_a * ry + cy;
        min_dx = min_dx.min(dx);
        max_dx = max_dx.max(dx);
        min_dy = min_dy.min(dy);
        max_dy = max_dy.max(dy);
    }

    let dst_w = dst.width() as i64;
    let dst_h = dst.height() as i64;

    let start_x = (min_dx.floor() as i64).max(0);
    let end_x = (max_dx.ceil() as i64).min(dst_w - 1);
    let start_y = (min_dy.floor() as i64).max(0);
    let end_y = (max_dy.ceil() as i64).min(dst_h - 1);

    if start_x > end_x || start_y > end_y {
        return;
    }

    for dy in start_y..=end_y {
        for dx in start_x..=end_x {
            // Inverse map: src = R^-1 * (dst - center) + src_center
            let rx = (dx as f64) - cx;
            let ry = (dy as f64) - cy;
            // R^-1 = [[cos, sin], [-sin, cos]] for clockwise rotation inverse
            let sx = cos_a * rx + sin_a * ry + scx;
            let sy = -sin_a * rx + cos_a * ry + scy;

            // Bilinear sample from src.
            if sx < 0.0 || sx >= sw || sy < 0.0 || sy >= sh {
                continue;
            }

            let color = bilinear_sample(src, sx, sy);
            if color[3] <= 0.0 {
                continue;
            }

            src_over_pixel(dst, dx as u32, dy as u32, color);
        }
    }
}

fn bilinear_sample(img: &RgbaImage, x: f64, y: f64) -> [f32; 4] {
    let w = img.width() as i64;
    let h = img.height() as i64;

    let x0 = x.floor() as i64;
    let y0 = y.floor() as i64;
    let fx = (x - x0 as f64) as f32;
    let fy = (y - y0 as f64) as f32;

    let get_pixel = |px: i64, py: i64| -> [f32; 4] {
        if px < 0 || px >= w || py < 0 || py >= h {
            return [0.0; 4];
        }
        let p = img.get_pixel(px as u32, py as u32);
        [unit(p[0]), unit(p[1]), unit(p[2]), unit(p[3])]
    };

    let p00 = get_pixel(x0, y0);
    let p10 = get_pixel(x0 + 1, y0);
    let p01 = get_pixel(x0, y0 + 1);
    let p11 = get_pixel(x0 + 1, y0 + 1);

    std::array::from_fn(|i| {
        let top = p00[i] * (1.0 - fx) + p10[i] * fx;
        let bottom = p01[i] * (1.0 - fx) + p11[i] * fx;
        top * (1.0 - fy) + bottom * fy
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

impl std::fmt::Debug for FontStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FontStore").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_draw_line_solid_horizontal() {
        let mut img = RgbaImage::new(20, 10);
        // Draw a solid horizontal line at y=5 from x=2 to x=17, width=1.
        draw_line(&mut img, 2, 5, 17, 5, 0xFF_FF_00_00, 1, 0, 0);

        // Pixels along the line should be painted (red).
        for x in 3..=16 {
            let px = img.get_pixel(x as u32, 5);
            assert!(px[3] > 0, "pixel at ({x}, 5) should be painted");
            // Check it's reddish.
            assert!(px[0] > 200, "pixel at ({x}, 5) should be red");
        }

        // Pixels far away should be untouched (transparent).
        let px_far = img.get_pixel(10, 0);
        assert_eq!(px_far[3], 0, "pixel far from line should be transparent");
        let px_far2 = img.get_pixel(0, 5);
        assert_eq!(px_far2[3], 0, "pixel before line start should be transparent");
    }

    #[test]
    fn test_draw_line_dashed_has_gaps() {
        let mut img = RgbaImage::new(100, 10);
        // Draw a dashed line (style 1: 3w on, 1w off) with width=2.
        draw_line(&mut img, 5, 5, 95, 5, 0xFF_00_FF_00, 2, 1, 0);

        // Count painted vs unpainted pixels along the line at y=5.
        let mut painted = 0;
        let mut unpainted = 0;
        for x in 6..=94 {
            let px = img.get_pixel(x as u32, 5);
            if px[3] > 0 {
                painted += 1;
            } else {
                unpainted += 1;
            }
        }

        assert!(painted > 0, "dashed line should have painted pixels");
        assert!(unpainted > 0, "dashed line should have unpainted gaps");
    }

    #[test]
    fn test_draw_rotated_0_degrees() {
        // Create a 4x4 opaque red source.
        let mut src = RgbaImage::new(4, 4);
        for y in 0..4 {
            for x in 0..4 {
                *src.get_pixel_mut(x, y) = Rgba([255, 0, 0, 255]);
            }
        }

        // Destination: 10x10 transparent.
        let mut dst = RgbaImage::new(10, 10);

        // Draw rotated by 0 degrees, centre at (5, 5).
        draw_rotated(&mut dst, &src, 0.0, 5.0, 5.0);

        // Pixel (5, 5) should be red (centre of the source maps to centre of dst).
        let center_px = dst.get_pixel(5, 5);
        assert!(center_px[3] > 200, "centre pixel should be opaque");
        assert!(center_px[0] > 200, "centre pixel should be red");

        // Pixel (0, 0) should be transparent.
        let corner_px = dst.get_pixel(0, 0);
        assert_eq!(corner_px[3], 0, "corner pixel should be transparent");
    }

    #[test]
    fn test_draw_rotated_90_degrees() {
        // Create a 4x2 source (width=4, height=2).
        let mut src = RgbaImage::new(4, 2);
        for y in 0..2 {
            for x in 0..4 {
                *src.get_pixel_mut(x, y) = Rgba([0, 255, 0, 255]);
            }
        }

        // Destination large enough.
        let mut dst = RgbaImage::new(20, 20);

        // Rotate 90 degrees clockwise around centre (10, 10).
        draw_rotated(&mut dst, &src, 90.0, 10.0, 10.0);

        // After 90-degree rotation, a 4x2 source becomes a 2-wide x 4-tall painted area.
        // Count painted pixels in columns and rows to verify the shape.
        let mut col_counts = [0u32; 20];
        let mut row_counts = [0u32; 20];

        for y in 0..20 {
            for x in 0..20 {
                if dst.get_pixel(x, y)[3] > 100 {
                    col_counts[x as usize] += 1;
                    row_counts[y as usize] += 1;
                }
            }
        }

        // The painted area should span roughly 2 columns and 4 rows.
        let painted_cols = col_counts.iter().filter(|&&c| c > 0).count();
        let painted_rows = row_counts.iter().filter(|&&r| r > 0).count();

        assert!(painted_cols <= 3, "rotated 90 should produce ~2-wide area, got {painted_cols} cols");
        assert!((3..=5).contains(&painted_rows), "rotated 90 should produce ~4-tall area, got {painted_rows} rows");
    }

    #[test]
    fn test_font_store_new_and_resolve_no_panic() {
        let mut store = FontStore::new(None);
        // resolve may return None in CI (no fonts), but must not panic.
        let _result = store.resolve("Arial");
        // Also try empty string and weird input.
        let _ = store.resolve("");
        let _ = store.resolve("\u{FF2D}\u{30B9}");
    }

    #[test]
    fn test_measure_text_empty() {
        // We can't easily create a FontVec without a font file, but we can test that
        // the function signature compiles and handles edge cases if we had a font.
        // For now, just verify the constants are correct.
        assert_eq!(STYLE_BOLD, 1);
        assert_eq!(STYLE_ITALIC, 2);
        assert_eq!(STYLE_STRIKEOUT, 4);
        assert_eq!(STYLE_UNDERLINE, 8);
    }

    #[test]
    fn test_normalize() {
        assert_eq!(normalize("Arial"), "arial");
        assert_eq!(normalize("  MS Gothic  "), "ms gothic");
        assert_eq!(normalize(""), "");
    }

    #[test]
    fn test_from_argb() {
        let color = from_argb(0xFF_12_34_56);
        assert_eq!(color[0], 0x12); // R
        assert_eq!(color[1], 0x34); // G
        assert_eq!(color[2], 0x56); // B
        assert_eq!(color[3], 0xFF); // A
    }

    #[test]
    fn test_src_over_transparent_source() {
        let mut dest = Rgba([100, 100, 100, 255]);
        src_over(&mut dest, [0.0, 0.0, 0.0, 0.0]);
        // Should be unchanged.
        assert_eq!(dest[0], 100);
        assert_eq!(dest[3], 255);
    }

    #[test]
    fn test_src_over_opaque_source() {
        let mut dest = Rgba([100, 100, 100, 255]);
        src_over(&mut dest, [1.0, 0.0, 0.0, 1.0]);
        // Should be fully red.
        assert!(dest[0] > 250);
        assert!(dest[1] < 10);
        assert_eq!(dest[3], 255);
    }

    #[test]
    fn test_stamp_disc() {
        let mut img = RgbaImage::new(10, 10);
        stamp_disc(&mut img, 5.0, 5.0, 3, [1.0, 0.0, 0.0, 1.0]);
        // Centre should be painted.
        assert!(img.get_pixel(5, 5)[3] > 200);
        // Far corner should not be.
        assert_eq!(img.get_pixel(0, 0)[3], 0);
    }

    #[test]
    fn test_bilinear_sample() {
        let mut img = RgbaImage::new(4, 4);
        for y in 0..4 {
            for x in 0..4 {
                *img.get_pixel_mut(x, y) = Rgba([128, 64, 32, 255]);
            }
        }
        let sample = bilinear_sample(&img, 1.5, 1.5);
        assert!((sample[0] - unit(128)).abs() < 0.01);
        assert!((sample[3] - 1.0).abs() < 0.01);
    }

    #[test]
    fn measure_text_counts_each_line_once() {
        let mut fonts = FontStore::new(None);
        // Hosts without any system font cannot measure.
        let Some(font) = fonts.resolve("MS Gothic") else { return };
        let (_, one) = measure_text(&font, "a", 20.0, 0);
        assert_eq!(measure_text(&font, "a\nb", 20.0, 0).1, one * 2);
    }

    #[test]
    fn drawing_with_extreme_coordinates_stays_in_bounds() {
        let mut img = RgbaImage::new(4, 4);
        draw_line(&mut img, i32::MIN, 1, i32::MAX, 1, 0xffff_0000, 1, 0, 0);
        draw_line(&mut img, i32::MAX, i32::MAX, i32::MAX, i32::MAX, 0xffff_0000, i32::MAX, 0, 0);
        fill_rect(&mut img, i32::MAX, i32::MAX, i32::MAX, i32::MAX, Rgba([255; 4]));
        assert_eq!(img.get_pixel(0, 1).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(0, 3).0, [0; 4]);
    }
}
