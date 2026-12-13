mod canvas;
mod cbg;
mod image_ops;
mod resources;
mod text_draw;

pub use cbg::{CbgEntry, CbgImages, CbgSnapshot, CbgState};
pub use image_ops::{
    ColorMatrix, GraphicsImage, load_image_from_memory, load_image_from_path,
    probe_image_dimensions_from_memory,
};
pub use text_draw::{FontStore, STYLE_BOLD, STYLE_ITALIC, STYLE_STRIKEOUT, STYLE_UNDERLINE, draw_line, draw_rotated, draw_text, draw_text_outlined, measure_text};
pub use resources::{AnimeFrame, ConstImage, ContentStore, Sprite, SpriteAnime, SpriteF, SpriteG, SpriteSource};

use serde::{Deserialize, Serialize};

pub const MAX_IMAGE_SIZE: i32 = 8192;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub(crate) fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let w = (i64::from(self.x) + i64::from(self.w))
            .min(i64::from(other.x) + i64::from(other.w)) - i64::from(x);
        let h = (i64::from(self.y) + i64::from(self.h))
            .min(i64::from(other.y) + i64::from(other.h)) - i64::from(y);
        (w > 0 && h > 0).then(|| Self::new(x, y, w as i32, h as i32))
    }
}

#[cfg(test)]
mod tests;
