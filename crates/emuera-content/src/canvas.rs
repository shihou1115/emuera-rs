//! Pixels of `GCREATE` canvases.
//!
//! Games compose hundreds of character pictures into canvases at startup (eraTW: 1902 canvases,
//! 470 MiB of RGBA) and then mostly leave them alone. Variations of one picture repeat most of
//! their pixels, so a canvas nothing is drawing to is kept as 16x16 tiles shared by every canvas
//! (eraTW: 18.6 k distinct tiles, under 20 MiB with the tile references), with fully transparent
//! tiles not stored at all. The pixels are decoded again on the next read or write.

use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use image::RgbaImage;
use rustc_hash::FxBuildHasher;

const TILE: u32 = 16;
const TILE_BYTES: usize = (TILE * TILE * 4) as usize;

type Tile = Arc<[u8; TILE_BYTES]>;

/// A canvas's pixels: decoded while in use, otherwise kept as shared tiles.
#[derive(Debug, Clone)]
pub(crate) struct Canvas {
    pixels: OnceLock<RgbaImage>,
    /// The tiled form; `None` once the decoded pixels may have changed.
    tiles: Option<Tiles>,
}

#[derive(Clone)]
struct Tiles {
    width: u32,
    height: u32,
    /// Row-major; `None` is a tile of zero bytes (transparent black).
    tiles: Box<[Option<Tile>]>,
}

impl std::fmt::Debug for Tiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tiles({}x{}, {} tiles)", self.width, self.height, self.tiles.len())
    }
}

impl Canvas {
    pub(crate) fn new(pixels: RgbaImage) -> Self {
        Self { pixels: OnceLock::from(pixels), tiles: None }
    }

    pub(crate) fn get(&self) -> &RgbaImage {
        self.pixels.get_or_init(|| self.tiles.as_ref().map_or_else(|| RgbaImage::new(0, 0), Tiles::decode))
    }

    pub(crate) fn get_color(&self, x: i64, y: i64) -> u32 {
        if let Some(pixels) = self.pixels.get() {
            return crate::image_ops::get_color(pixels, x, y);
        }
        self.tiles.as_ref().map_or(0, |tiles| tiles.get_color(x, y))
    }

    /// The pixels for writing; the tiled form no longer matches them afterwards.
    pub(crate) fn get_mut(&mut self) -> &mut RgbaImage {
        self.get();
        self.tiles = None;
        self.pixels.get_mut().expect("decoded above")
    }

    pub(crate) fn dimensions(&self) -> (u32, u32) {
        match (&self.tiles, self.pixels.get()) {
            (Some(tiles), _) => (tiles.width, tiles.height),
            (None, Some(pixels)) => pixels.dimensions(),
            (None, None) => (0, 0),
        }
    }

    /// Bytes held as decoded pixels.
    pub(crate) fn decoded_bytes(&self) -> usize {
        self.pixels.get().map_or(0, |pixels| pixels.as_raw().len())
    }

    /// Drops the decoded pixels, tiling them first if they changed since the last call.
    pub(crate) fn compact(&mut self, store: &mut TileStore) {
        if self.tiles.is_none() {
            let Some(pixels) = self.pixels.get() else { return };
            if pixels.width() == 0 || pixels.height() == 0 {
                return;
            }
            self.tiles = Some(store.split(pixels));
        }
        self.pixels = OnceLock::new();
    }
}

impl PartialEq for Canvas {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl Tiles {
    fn columns(&self) -> u32 {
        self.width.div_ceil(TILE)
    }

    fn decode(&self) -> RgbaImage {
        let mut image = RgbaImage::new(self.width, self.height);
        let stride = self.width as usize * 4;
        let columns = self.columns() as usize;
        let raw: &mut [u8] = &mut image;
        for (index, tile) in self.tiles.iter().enumerate() {
            let Some(tile) = tile else { continue };
            let (x0, y0) = ((index % columns) as u32 * TILE, (index / columns) as u32 * TILE);
            let row_bytes = (TILE.min(self.width - x0) * 4) as usize;
            for row in 0..TILE.min(self.height - y0) {
                let start = (y0 + row) as usize * stride + x0 as usize * 4;
                let from = row as usize * TILE as usize * 4;
                raw[start..start + row_bytes].copy_from_slice(&tile[from..from + row_bytes]);
            }
        }
        image
    }

    fn get_color(&self, x: i64, y: i64) -> u32 {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return 0;
        };
        if x >= self.width || y >= self.height {
            return 0;
        }
        let tx = x / TILE;
        let ty = y / TILE;
        let index = ty as usize * self.columns() as usize + tx as usize;
        let Some(Some(tile)) = self.tiles.get(index) else {
            return 0;
        };
        let lx = (x % TILE) as usize;
        let ly = (y % TILE) as usize;
        let offset = (ly * TILE as usize + lx) * 4;
        let [r, g, b, a] = [tile[offset], tile[offset + 1], tile[offset + 2], tile[offset + 3]];
        u32::from_be_bytes([a, r, g, b])
    }
}

/// The distinct tiles of every tiled canvas.
#[derive(Default)]
pub(crate) struct TileStore {
    tiles: HashSet<Tile, FxBuildHasher>,
}

impl std::fmt::Debug for TileStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TileStore({} tiles)", self.tiles.len())
    }
}

impl TileStore {
    fn split(&mut self, image: &RgbaImage) -> Tiles {
        let (width, height) = image.dimensions();
        let stride = width as usize * 4;
        let raw = image.as_raw();
        let mut tiles = Vec::with_capacity((width.div_ceil(TILE) * height.div_ceil(TILE)) as usize);
        let mut scratch = [0u8; TILE_BYTES];
        for y0 in (0..height).step_by(TILE as usize) {
            for x0 in (0..width).step_by(TILE as usize) {
                let (columns, rows) = (TILE.min(width - x0), TILE.min(height - y0));
                if columns < TILE || rows < TILE {
                    scratch.fill(0);
                }
                let row_bytes = columns as usize * 4;
                for row in 0..rows {
                    let start = (y0 + row) as usize * stride + x0 as usize * 4;
                    let to = row as usize * TILE as usize * 4;
                    scratch[to..to + row_bytes].copy_from_slice(&raw[start..start + row_bytes]);
                }
                tiles.push(self.intern(&scratch));
            }
        }
        Tiles { width, height, tiles: tiles.into_boxed_slice() }
    }

    fn intern(&mut self, tile: &[u8; TILE_BYTES]) -> Option<Tile> {
        if tile.iter().all(|&byte| byte == 0) {
            return None;
        }
        if let Some(shared) = self.tiles.get(tile) {
            return Some(Arc::clone(shared));
        }
        let shared = Arc::new(*tile);
        self.tiles.insert(Arc::clone(&shared));
        Some(shared)
    }

    /// Forgets the tiles no canvas uses any more and shrinks excess bucket capacity after bursts.
    pub(crate) fn prune(&mut self) -> usize {
        let before = self.tiles.len();
        self.tiles.retain(|tile| Arc::strong_count(tile) > 1);
        let threshold = self.tiles.len().saturating_mul(4).max(4096);
        if self.tiles.capacity() > threshold {
            self.tiles.shrink_to(self.tiles.len().saturating_mul(2));
        }
        before - self.tiles.len()
    }

    pub(crate) fn len(&self) -> usize {
        self.tiles.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn picture(width: u32, height: u32, seed: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            if (x + y) % 5 == 0 {
                Rgba([0; 4])
            } else if y < height / 2 {
                Rgba([x as u8, y as u8, 7, 255])
            } else {
                Rgba([(x * seed) as u8, (y ^ seed) as u8, seed as u8, (x + y) as u8])
            }
        })
    }

    #[test]
    fn tiled_canvases_decode_to_the_same_pixels() {
        let mut store = TileStore::default();
        for (width, height) in [(1, 1), (16, 16), (17, 33), (300, 270), (5, 40)] {
            let image = picture(width, height, width + height);
            let mut canvas = Canvas::new(image.clone());
            canvas.compact(&mut store);
            assert_eq!(canvas.decoded_bytes(), 0);
            assert_eq!(canvas.dimensions(), (width, height));
            assert_eq!(canvas.get(), &image);
            // Clean pixels are dropped without tiling them again.
            canvas.compact(&mut store);
            assert_eq!(canvas.get(), &image);
        }
    }

    #[test]
    fn written_canvases_are_tiled_again() {
        let mut store = TileStore::default();
        let mut canvas = Canvas::new(picture(40, 40, 3));
        canvas.compact(&mut store);
        canvas.get_mut().put_pixel(39, 39, Rgba([1, 2, 3, 4]));
        canvas.compact(&mut store);
        assert_eq!(canvas.get().get_pixel(39, 39), &Rgba([1, 2, 3, 4]));
        assert_eq!(canvas.get().get_pixel(38, 1), picture(40, 40, 3).get_pixel(38, 1));
    }

    #[test]
    fn canvases_share_tiles_and_unused_ones_are_pruned() {
        let mut store = TileStore::default();
        let shared = picture(64, 64, 9);
        let mut variant = shared.clone();
        variant.put_pixel(0, 0, Rgba([255; 4]));
        let mut first = Canvas::new(shared);
        let mut second = Canvas::new(variant);
        let empty = Canvas::new(RgbaImage::new(64, 64));
        first.compact(&mut store);
        let distinct = store.len();
        second.compact(&mut store);
        assert_eq!(store.len(), distinct + 1, "only the changed tile is new");
        let mut empty = empty;
        empty.compact(&mut store);
        assert_eq!(store.len(), distinct + 1, "transparent tiles are not stored");
        drop(second);
        assert_eq!(store.prune(), 1);
        assert_eq!(store.len(), distinct);
        assert_eq!(empty.get(), &RgbaImage::new(64, 64));
    }

    #[test]
    fn get_color_reads_tiled_canvas_without_decoding() {
        let mut store = TileStore::default();
        let image = picture(37, 29, 11);
        let mut canvas = Canvas::new(image.clone());
        canvas.compact(&mut store);
        assert_eq!(canvas.decoded_bytes(), 0);
        for (x, y) in [(0, 0), (15, 15), (16, 0), (36, 28), (5, 0), (-1, 0), (0, -1), (37, 0), (0, 29)] {
            let expected = if x >= 0 && y >= 0 && x < 37 && y < 29 {
                let p = image.get_pixel(x as u32, y as u32).0;
                u32::from_be_bytes([p[3], p[0], p[1], p[2]])
            } else {
                0
            };
            assert_eq!(canvas.get_color(i64::from(x), i64::from(y)), expected, "at ({x}, {y})");
        }
        assert_eq!(canvas.decoded_bytes(), 0, "pixel read must not decode tiled canvas");
    }

    #[test]
    fn prune_returns_count_and_shrinks_excess_capacity() {
        let mut store = TileStore::default();
        let mut canvases: Vec<Canvas> = (0..10)
            .map(|seed| {
                let mut c = Canvas::new(picture(512, 512, seed + 1));
                c.compact(&mut store);
                c
            })
            .collect();
        let peak_len = store.len();
        assert!(peak_len > 4096);
        let peak_cap = store.tiles.capacity();
        canvases.clear();
        assert_eq!(store.prune(), peak_len);
        assert!(store.is_empty());
        assert!(store.tiles.capacity() < peak_cap, "capacity {} should shrink below peak {}", store.tiles.capacity(), peak_cap);
    }
}
