use std::{cell::Cell, collections::{HashMap, VecDeque, hash_map::Entry}, fs, ops::Deref, path::{Component, Path, PathBuf}, sync::{Arc, Mutex}};

use emuera_core::{Config, DiagnosticSink, EmueraError, ScriptPosition, WarningLevel, decode_era_bytes};
use image::RgbaImage;

use crate::{ColorMatrix, GraphicsImage, MAX_IMAGE_SIZE, Rect, canvas::TileStore, image_ops::{get_color, load_image_from_path, png}};

const DEFAULT_IMAGE_CACHE_BYTES: usize = 128 * 1024 * 1024;
/// Decoded graphics pixels allowed before scripts that draw are interrupted to tile them.
const DECODED_GRAPHICS_BYTES: usize = 64 * 1024 * 1024;
/// Decoded graphics pixels kept while the script waits for input, so a canvas redrawn every
/// frame of a `TINPUT` animation is not tiled and decoded again each time.
const IDLE_DECODED_GRAPHICS_BYTES: usize = 16 * 1024 * 1024;
/// Graphics writes between checks of [`DECODED_GRAPHICS_BYTES`].
const GRAPHICS_WRITES_PER_CHECK: u32 = 16;

#[derive(Debug, Clone)]
pub struct ConstImage {
    pub bitmap: RgbaImage,
}

impl ConstImage {
    pub fn load(path: impl AsRef<Path>) -> image::ImageResult<Self> {
        Ok(Self { bitmap: image::open(path)?.to_rgba8() })
    }
}

#[derive(Debug, Clone)]
struct ConstImageMeta {
    path: PathBuf,
    width: u32,
    height: u32,
}

#[derive(Debug, Clone)]
struct CachedBitmap {
    image: Arc<RgbaImage>,
    bytes: usize,
    last_used: u64,
}

#[derive(Debug)]
struct ImageCache {
    entries: HashMap<String, CachedBitmap>,
    total_bytes: usize,
    max_bytes: usize,
    clock: u64,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            max_bytes: DEFAULT_IMAGE_CACHE_BYTES,
            clock: 0,
        }
    }
}

impl ImageCache {
    fn get(&mut self, key: &str) -> Option<Arc<RgbaImage>> {
        let entry = self.entries.get_mut(key)?;
        self.clock = self.clock.wrapping_add(1);
        entry.last_used = self.clock;
        Some(Arc::clone(&entry.image))
    }

    fn insert(&mut self, key: String, image: Arc<RgbaImage>) {
        if let Some(prev) = self.entries.remove(&key) {
            self.total_bytes -= prev.bytes;
        }
        let bytes = image.as_raw().len();
        if self.max_bytes == 0 || bytes > self.max_bytes {
            return;
        }
        self.evict_to(self.max_bytes - bytes);
        self.clock = self.clock.wrapping_add(1);
        self.entries.insert(key, CachedBitmap { image, bytes, last_used: self.clock });
        self.total_bytes += bytes;
    }

    fn evict_to(&mut self, limit: usize) {
        while self.total_bytes > limit || (self.max_bytes == 0 && !self.entries.is_empty()) {
            let victim = self.entries.iter()
                .max_by_key(|(key, entry)| (self.clock.wrapping_sub(entry.last_used), *key))
                .map(|(key, _)| key.clone())
                .expect("cache bytes are accounted for by its entries");
            self.total_bytes -= self.entries.remove(&victim).unwrap().bytes;
        }
    }


    fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
        self.clock = 0;
    }
}

pub(crate) enum BitmapRef<'a> {
    Borrowed(&'a RgbaImage),
    Cached(Arc<RgbaImage>),
}

impl Deref for BitmapRef<'_> {
    type Target = RgbaImage;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Borrowed(image) => image,
            Self::Cached(image) => image,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpriteSource {
    File(String),
    Graphics { id: i32, epoch: u64 },
}

impl SpriteSource {
    fn bitmap<'a>(&self, content: &'a ContentStore) -> Option<BitmapRef<'a>> {
        match self {
            Self::File(path) => content.const_image_bitmap(path).map(BitmapRef::Cached),
            Self::Graphics { id, epoch } => content.graphics.get(id)
                .filter(|image| image.epoch == *epoch)?
                .bitmap()
                .map(BitmapRef::Borrowed),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SpriteF {
    pub parent: String,
    pub src_rect: Rect,
    pub dest_base_size: (i32, i32),
    pub dest_base_pos: (i32, i32),
}

#[derive(Debug, Clone)]
pub struct SpriteG {
    pub graphics_id: i32,
    pub graphics_epoch: u64,
    pub src_rect: Rect,
    pub dest_base_size: (i32, i32),
    pub dest_base_pos: (i32, i32),
}

impl SpriteG {
    pub fn new(graphics: &GraphicsImage, src_rect: Rect) -> Self {
        let (max_w, max_h) = graphics.size().map_or((MAX_IMAGE_SIZE, MAX_IMAGE_SIZE), |(w, h)| {
            (
                i32::try_from(w).unwrap_or(MAX_IMAGE_SIZE).max(MAX_IMAGE_SIZE),
                i32::try_from(h).unwrap_or(MAX_IMAGE_SIZE).max(MAX_IMAGE_SIZE),
            )
        });
        Self {
            graphics_id: graphics.id,
            graphics_epoch: graphics.epoch,
            src_rect,
            dest_base_size: (
                src_rect.w.saturating_abs().min(max_w),
                src_rect.h.saturating_abs().min(max_h),
            ),
            dest_base_pos: (0, 0),
        }
    }

    fn source(&self) -> SpriteSource {
        SpriteSource::Graphics { id: self.graphics_id, epoch: self.graphics_epoch }
    }

    pub fn is_created(&self, content: &ContentStore) -> bool {
        content.graphics.get(&self.graphics_id)
            .is_some_and(|image| image.epoch == self.graphics_epoch && image.is_created())
    }
}

#[derive(Debug, Clone)]
pub struct AnimeFrame {
    pub source: Option<SpriteSource>,
    pub src_rect: Rect,
    pub offset: (i32, i32),
    pub delay_ms: u64,
}

#[derive(Debug, Clone)]
pub struct SpriteAnime {
    pub dest_base_size: (i32, i32),
    pub dest_base_pos: (i32, i32),
    frames: Vec<AnimeFrame>,
    total_time_ms: u64,
    start_time_ms: Cell<Option<u64>>,
}

impl SpriteAnime {
    pub fn new(w: i32, h: i32) -> Self {
        Self {
            dest_base_size: (w, h),
            dest_base_pos: (0, 0),
            frames: Vec::new(),
            total_time_ms: 0,
            start_time_ms: Cell::new(None),
        }
    }

    pub fn add_frame(&mut self, source: SpriteSource, mut src_rect: Rect, mut offset: (i32, i32), delay_ms: i32) {
        let bounds = Rect::new(0, 0, self.dest_base_size.0, self.dest_base_size.1);
        let placed = Rect::new(offset.0, offset.1, src_rect.w, src_rect.h);
        let source = placed.intersection(bounds).map(|clipped| {
            offset = (clipped.x, clipped.y);
            // Emuera clips the size and destination while retaining the source origin.
            src_rect.w = clipped.w;
            src_rect.h = clipped.h;
            source
        });
        let delay_ms = delay_ms.max(1) as u64;
        self.total_time_ms += delay_ms;
        self.frames.push(AnimeFrame { source, src_rect, offset, delay_ms });
    }

    pub fn reset_time(&self) {
        self.start_time_ms.set(None);
    }

    pub fn active_frame(&self, now_ms: u64) -> Option<&AnimeFrame> {
        if self.total_time_ms == 0 {
            return None;
        }
        let start = self.start_time_ms.get().unwrap_or_else(|| {
            self.start_time_ms.set(Some(now_ms));
            now_ms
        });
        let mut elapsed = now_ms.saturating_sub(start) % self.total_time_ms;
        for frame in &self.frames {
            // C# parity (`CroppedImage.cs`): `time -= delay; if (time <= 0)`.
            if elapsed <= frame.delay_ms {
                return Some(frame);
            }
            elapsed -= frame.delay_ms;
        }
        None
    }
}

#[derive(Debug, Clone)]
pub enum Sprite {
    SpriteF(SpriteF),
    SpriteG(SpriteG),
    SpriteAnime(SpriteAnime),
}

impl Sprite {
    pub fn is_created(&self, content: &ContentStore) -> bool {
        match self {
            Self::SpriteF(sprite) => content.const_images.contains_key(&sprite.parent),
            Self::SpriteG(sprite) => sprite.is_created(content),
            Self::SpriteAnime(_) => true,
        }
    }

    pub fn size(&self) -> (i32, i32) {
        match self {
            Self::SpriteF(sprite) => sprite.dest_base_size,
            Self::SpriteG(sprite) => sprite.dest_base_size,
            Self::SpriteAnime(sprite) => sprite.dest_base_size,
        }
    }

    pub fn dest_base_pos(&self) -> (i32, i32) {
        match self {
            Self::SpriteF(sprite) => sprite.dest_base_pos,
            Self::SpriteG(sprite) => sprite.dest_base_pos,
            Self::SpriteAnime(sprite) => sprite.dest_base_pos,
        }
    }

    fn single_source<'a>(&self, content: &'a ContentStore) -> Option<(BitmapRef<'a>, Rect, (i32, i32))> {
        match self {
            Self::SpriteF(sprite) => Some((
                BitmapRef::Cached(content.const_image_bitmap(&sprite.parent)?),
                sprite.src_rect, sprite.dest_base_pos,
            )),
            Self::SpriteG(sprite) => Some((
                sprite.source().bitmap(content)?, sprite.src_rect, sprite.dest_base_pos,
            )),
            Self::SpriteAnime(_) => None,
        }
    }

    pub(crate) fn draw_plan<'a>(&self, content: &'a ContentStore, dest: Rect, now_ms: u64) -> Option<(BitmapRef<'a>, Rect, Rect)> {
        self.draw_plan_with_offset(content, dest, now_ms, true)
    }

    pub(crate) fn draw_plan_with_offset<'a>(
        &self,
        content: &'a ContentStore,
        mut dest: Rect,
        now_ms: u64,
        include_base_pos: bool,
    ) -> Option<(BitmapRef<'a>, Rect, Rect)> {
        if let Self::SpriteAnime(sprite) = self {
            let frame = sprite.active_frame(now_ms)?;
            let image = frame.source.as_ref()?.bitmap(content)?;
            let (w, h) = sprite.dest_base_size;
            if w == 0 || h == 0 {
                return None;
            }
            let (x, y) = if include_base_pos { sprite.dest_base_pos } else { (0, 0) };
            dest.x = dest.x.saturating_add(scale(i64::from(x) + i64::from(frame.offset.0), dest.w, w));
            dest.y = dest.y.saturating_add(scale(i64::from(y) + i64::from(frame.offset.1), dest.h, h));
            dest.w = scale(i64::from(frame.src_rect.w), dest.w, w);
            dest.h = scale(i64::from(frame.src_rect.h), dest.h, h);
            return Some((image, dest, frame.src_rect));
        }
        let (image, src, pos) = self.single_source(content)?;
        if src.w == 0 || src.h == 0 {
            return None;
        }
        if include_base_pos {
            dest.x = dest.x.saturating_add(scale(i64::from(pos.0), dest.w, src.w));
            dest.y = dest.y.saturating_add(scale(i64::from(pos.1), dest.h, src.h));
        }
        Some((image, dest, src))
    }
}

fn scale(value: i64, dest: i32, source: i32) -> i32 {
    (i128::from(value) * i128::from(dest) / i128::from(source))
        .clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
}

// Long mixed-case ASCII names use a scan when the scratch space is insufficient.
fn normalized<'a>(name: &'a str, scratch: &'a mut [u8; 256]) -> Option<std::borrow::Cow<'a, str>> {
    if !name.is_ascii() { return Some(name.to_uppercase().into()); }
    if !name.bytes().any(|c| c.is_ascii_lowercase()) { return Some(name.into()); }
    let out = scratch.get_mut(..name.len())?;
    out.copy_from_slice(name.as_bytes());
    out.make_ascii_uppercase();
    Some(std::str::from_utf8(out).unwrap().into())
}

#[derive(Debug)]
struct EncodedSprite {
    name: String,
    revision: u64,
    mime: &'static str,
    bytes: Vec<u8>,
}

#[derive(Debug, Default)]
struct SpriteCache {
    entries: VecDeque<EncodedSprite>,
    bytes: usize,
}

impl SpriteCache {
    fn get(&mut self, name: &str, revision: u64) -> Option<(Vec<u8>, &'static str, bool)> {
        let i = self.entries.iter().position(|e| e.revision == revision && e.name == name)?;
        let hit = self.entries.remove(i)?;
        let result = (hit.bytes.clone(), hit.mime, true);
        self.entries.push_back(hit);
        Some(result)
    }

    fn insert(&mut self, entry: EncodedSprite) {
        const LIMIT: usize = 64 * 1024 * 1024;
        if entry.bytes.len() > LIMIT { return; }
        while self.entries.len() >= 1024 || self.bytes + entry.bytes.len() > LIMIT {
            self.bytes -= self.entries.pop_front().unwrap().bytes.len();
        }
        self.bytes += entry.bytes.len();
        self.entries.push_back(entry);
    }
}

#[derive(Debug, Default)]
pub struct ContentStore {
    const_images: HashMap<String, ConstImageMeta>,
    image_cache: Mutex<ImageCache>,
    sprites: HashMap<String, Sprite>,
    encoded: SpriteCache,
    graphics: HashMap<i32, GraphicsImage>,
    /// Tiles of the graphics that are not being drawn to (see `canvas`).
    tiles: TileStore,
    /// True once graphics writes/disposals since the last prune may have orphaned shared tiles.
    tiles_dirty: bool,
    graphics_writes: u32,
    graphics_epoch: u64,
    asset_revision: u64,
    /// Fonts for GDRAWTEXT / GGETTEXTSIZE (game `font/` folder, then system fonts).
    pub fonts: crate::FontStore,
    /// The `resources/` root the registered images were resolved against; lazy loads re-verify
    /// each path against it so a file swapped for a symlink after loading is never followed.
    resource_root: Option<ResourceRoot>,
}

type ProbedImages = HashMap<String, (PathBuf, image::ImageResult<(u32, u32)>)>;

impl ContentStore {
    fn const_image_bitmap(&self, key: &str) -> Option<Arc<RgbaImage>> {
        if let Some(hit) = self.image_cache.lock().unwrap_or_else(|e| e.into_inner()).get(key) {
            return Some(hit);
        }
        let path = &self.const_images.get(key)?.path;
        let verified;
        let path = match &self.resource_root {
            Some(root) => {
                verified = root.verify_path(path)?;
                &verified
            }
            None => path,
        };
        let image = Arc::new(load_image_from_path(path).ok()?);
        let mut cache = self.image_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = cache.get(key) {
            return Some(existing);
        }
        cache.insert(key.to_owned(), Arc::clone(&image));
        Some(image)
    }

    /// Sets the decoded image budget in bytes and immediately evicts least recently used images.
    /// A zero budget disables caching.
    pub fn set_image_cache_limit(&self, max_bytes: usize) {
        let mut cache = self.image_cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.max_bytes = max_bytes;
        cache.evict_to(max_bytes);
    }

    pub fn image_cache_limit(&self) -> usize {
        self.image_cache.lock().unwrap_or_else(|e| e.into_inner()).max_bytes
    }

    pub fn clear_image_cache(&self) {
        self.image_cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Bytes retained by the cache, excluding decoded images held by active callers.
    pub fn image_cache_bytes(&self) -> usize {
        self.image_cache.lock().unwrap_or_else(|e| e.into_inner()).total_bytes
    }

    #[cfg(test)]
    pub(crate) fn set_image_cache_budget(&mut self, max_bytes: usize) {
        self.set_image_cache_limit(max_bytes);
    }

    #[cfg(test)]
    pub(crate) fn image_cache_stats(&self) -> (usize, usize) {
        let cache = self.image_cache.lock().unwrap_or_else(|e| e.into_inner());
        (cache.entries.len(), cache.total_bytes)
    }

    fn bump_revision(&mut self) {
        self.asset_revision = self.asset_revision.wrapping_add(1);
        self.encoded = SpriteCache::default();
    }

    pub fn asset_revision(&self) -> u64 {
        self.asset_revision
    }

    pub fn graphics(&self, id: i32) -> Option<&GraphicsImage> {
        self.graphics.get(&id)
    }

    pub fn graphics_mut(&mut self, id: i32) -> &mut GraphicsImage {
        self.note_graphics_write(id);
        self.graphics.entry(id).or_insert_with(|| GraphicsImage::with_epoch(id, self.graphics_epoch))
    }

    /// Scripts composing hundreds of pictures before their first input would otherwise hold all
    /// of them decoded at once; past the budget, everything but the image written is tiled.
    fn note_graphics_write(&mut self, id: i32) {
        self.bump_revision();
        if !self.tiles.is_empty() {
            self.tiles_dirty = true;
        }
        self.graphics_writes += 1;
        if self.graphics_writes >= GRAPHICS_WRITES_PER_CHECK {
            self.graphics_writes = 0;
            if self.decoded_graphics_bytes() > DECODED_GRAPHICS_BYTES {
                self.compact_graphics_except(Some(id));
            }
        }
    }

    /// Disposes a created graphics slot, freeing its map entry while preserving `graphics_epoch`
    /// semantics on re-creation and marking any shared tiles for lazy pruning on idle.
    pub fn dispose_graphics(&mut self, id: i32) -> bool {
        let Some(existing) = self.graphics.get(&id) else {
            return false;
        };
        if !existing.is_created() {
            return false;
        }
        if existing.epoch == self.graphics_epoch {
            self.graphics.remove(&id);
            let threshold = self.graphics.len().saturating_mul(4).max(1024);
            if self.graphics.capacity() > threshold {
                self.graphics.shrink_to(self.graphics.len().saturating_mul(2));
            }
        } else if let Some(slot) = self.graphics.get_mut(&id) {
            slot.g_dispose();
        }
        self.bump_revision();
        if !self.tiles.is_empty() {
            self.tiles_dirty = true;
            if self.graphics.is_empty() {
                self.tiles.prune();
                self.tiles_dirty = false;
            }
        }
        true
    }

    /// Call when the script stops for input: past a small budget, keeps the pixels of every
    /// graphics image as shared tiles until they are used again, and prunes orphaned tiles from
    /// disposed/overwritten graphics even while live decoded pixels stay below budget.
    pub fn compact_idle_graphics(&mut self) {
        if self.decoded_graphics_bytes() > IDLE_DECODED_GRAPHICS_BYTES {
            self.compact_graphics_except(None);
            // The freed pixels are not needed until the next input: give the pages back now.
            emuera_core::reclaim_memory();
        } else if self.tiles_dirty && !self.tiles.is_empty() {
            let pruned = self.tiles.prune();
            self.tiles_dirty = false;
            if pruned > 0 {
                emuera_core::reclaim_memory();
            }
        }
    }

    fn decoded_graphics_bytes(&self) -> usize {
        self.graphics.values().map(GraphicsImage::decoded_bytes).sum()
    }

    fn compact_graphics_except(&mut self, keep: Option<i32>) {
        for (id, image) in &mut self.graphics {
            if Some(*id) != keep {
                image.compact(&mut self.tiles);
            }
        }
        self.tiles.prune();
        self.tiles_dirty = false;
        self.graphics_writes = 0;
    }

    /// Bytes of graphics pixels currently decoded, how many tiles hold the rest, and the bytes
    /// all the created images would take decoded.
    #[doc(hidden)]
    pub fn graphics_memory(&self) -> (usize, usize, usize) {
        let pixels = self.graphics.values().filter_map(GraphicsImage::size).map(|(w, h)| w as usize * h as usize * 4);
        (self.decoded_graphics_bytes(), self.tiles.len(), pixels.sum())
    }

    pub fn sprite(&self, name: &str) -> Option<&Sprite> {
        match normalized(name, &mut [0; 256]) {
            Some(key) => self.sprites.get(key.as_ref()),
            None => self.sprites.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v),
        }
    }

    pub fn sprite_mut(&mut self, name: &str) -> Option<&mut Sprite> {
        self.bump_revision();
        match normalized(name, &mut [0; 256]) {
            Some(key) => self.sprites.get_mut(key.as_ref()),
            None => self.sprites.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v),
        }
    }

    pub fn insert_sprite(&mut self, name: &str, sprite: Sprite) {
        self.bump_revision();
        self.sprites.insert(name.to_uppercase(), sprite);
    }

    /// EM+EE `SPRITEDISPOSEALL`: disposes sprites made by ERB (SpriteG / animations), and with
    /// `include_csv` also the resource-CSV sprites. Returns how many were removed.
    pub fn sprite_dispose_all(&mut self, include_csv: bool) -> usize {
        let before = self.sprites.len();
        self.sprites.retain(|_, s| !include_csv && matches!(s, Sprite::SpriteF(_)));
        let removed = before - self.sprites.len();
        if removed > 0 {
            self.bump_revision();
        }
        removed
    }

    pub fn sprite_dispose(&mut self, name: &str) -> bool {
        let removed = match normalized(name, &mut [0; 256]) {
            Some(key) => self.sprites.remove(key.as_ref()).is_some(),
            None => {
                let before = self.sprites.len();
                self.sprites.retain(|key, _| !key.eq_ignore_ascii_case(name));
                before != self.sprites.len()
            }
        };
        if removed {
            self.bump_revision();
        }
        removed
    }

    /// Intentional parity improvement over C# `Creator.Method.cs:3283` (whose missing parens
    /// around `<<` caused precedence garbage): returns true `0xAARRGGBB` matching `GGETCOLOR`.
    pub fn sprite_get_color(&self, name: &str, x: i32, y: i32) -> Result<u32, EmueraError> {
        let Some(sprite) = self.sprite(name) else { return Ok(0) };
        match sprite {
            Sprite::SpriteAnime(_) => {
                Err(EmueraError::code("SPRITEGETCOLOR does not support animated sprites"))
            }
            Sprite::SpriteG(sprite) => Ok(self
                .graphics
                .get(&sprite.graphics_id)
                .filter(|image| image.epoch == sprite.graphics_epoch && image.is_created())
                .map_or(0, |image| {
                    image.g_get_color_i64(
                        i64::from(sprite.src_rect.x) + i64::from(x),
                        i64::from(sprite.src_rect.y) + i64::from(y),
                    )
                })),
            Sprite::SpriteF(_) => Ok(sprite.single_source(self).map_or(0, |(bitmap, src, _)| {
                get_color(&bitmap, i64::from(src.x) + i64::from(x), i64::from(src.y) + i64::from(y))
            })),
        }
    }

    pub fn sprite_size(&self, name: &str) -> Option<(i32, i32)> {
        let sprite = self.sprite(name)?;
        sprite.is_created(self).then(|| sprite.size())
    }

    /// Declared `DestBaseSize` regardless of whether a backing graphics bitmap is currently created.
    pub fn sprite_base_size(&self, name: &str) -> Option<(i32, i32)> {
        self.sprite(name).map(Sprite::size)
    }

    /// Configured `DestBasePosition` offset (`SPRITESETPOS` / `SPRITEMOVE` / CSV columns 6..=7).
    pub fn sprite_pos(&self, name: &str) -> Option<(i32, i32)> {
        self.sprite(name).map(Sprite::dest_base_pos)
    }

    pub fn draw_graphics(&mut self, dest_id: i32, src_id: i32, dest: Rect, src: Rect, cm: Option<&ColorMatrix>) {
        self.note_graphics_write(dest_id);
        if dest_id == src_id {
            if let Some(image) = self.graphics.get_mut(&dest_id) {
                image.g_draw_self(dest, src, cm);
            }
        } else if let [Some(target), Some(source)] = self.graphics.get_disjoint_mut([&dest_id, &src_id]) {
            target.g_draw_g(source, dest, src, cm);
        }
    }

    pub fn draw_graphics_with_mask(&mut self, dest_id: i32, src_id: i32, mask_id: i32, x: i32, y: i32) {
        self.note_graphics_write(dest_id);
        // Removing the target gives independent access to the other inputs.
        let Some(mut target) = self.graphics.remove(&dest_id) else { return };
        let original = (dest_id == src_id || dest_id == mask_id).then(|| target.canvas.get().clone());
        let bitmap = |id| {
            if id == dest_id { original.as_ref() } else { self.graphics.get(&id)?.bitmap() }
        };
        if let (Some(src), Some(mask)) = (bitmap(src_id), bitmap(mask_id)) {
            target.draw_mask(src, mask, x, y);
        }
        self.graphics.insert(dest_id, target);
    }

    pub fn draw_sprite(&mut self, dest_id: i32, name: &str, dest: Rect, cm: Option<&ColorMatrix>, now_ms: u64) {
        self.note_graphics_write(dest_id);
        // Take the target out so the source bitmap can be borrowed instead of cloned (a sheet
        // image is often megabytes and games draw dozens of sprites per screen).
        let Some(mut target) = self.graphics.remove(&dest_id) else { return };
        let drawn = match self.sprite(name) {
            Some(sprite) => match sprite.draw_plan(self, dest, now_ms) {
                Some((bitmap, dest, source)) => {
                    target.draw(&bitmap, dest, source, cm);
                    true
                }
                None => false,
            },
            None => true,
        };
        self.graphics.insert(dest_id, target);
        if drawn {
            return;
        }
        // The sprite's source may be the target itself (not borrowable while taken out).
        let Some(sprite) = self.sprite(name) else { return };
        let Some((bitmap, dest, source)) = sprite.draw_plan(self, dest, now_ms) else { return };
        let bitmap = (*bitmap).clone();
        if let Some(target) = self.graphics.get_mut(&dest_id) {
            target.draw(&bitmap, dest, source, cm);
        }
    }

    pub fn render_sprite_png(&mut self, name: &str, now_ms: u64) -> Option<Vec<u8>> {
        self.sprite_png(name, now_ms)
    }

    pub fn render_sprite_asset(&mut self, name: &str, now_ms: u64) -> Option<(Vec<u8>, &'static str, bool)> {
        let key = name.to_uppercase();
        if let Some(hit) = self.encoded.get(&key, self.asset_revision) { return Some(hit); }
        let Sprite::SpriteF(sprite) = self.sprites.get(&key)? else {
            return Some((self.sprite_png(name, now_ms)?, "image/png", false));
        };
        let raw = self.whole_file_asset(sprite);
        let (bytes, mime) = match raw {
            Some(asset) => asset,
            None => (self.sprite_png(name, now_ms)?, "image/png"),
        };
        self.encoded.insert(EncodedSprite { name: key, revision: self.asset_revision, mime, bytes: bytes.clone() });
        Some((bytes, mime, true))
    }

    fn whole_file_asset(&self, sprite: &SpriteF) -> Option<(Vec<u8>, &'static str)> {
        let meta = self.const_images.get(&sprite.parent)?;
        let full = Rect::new(0, 0, meta.width as i32, meta.height as i32);
        if sprite.src_rect != full || sprite.dest_base_size != (full.w, full.h) {
            return None;
        }
        let ext = meta.path.extension()?.to_str()?;
        let (mime, format, animation) = if ext.eq_ignore_ascii_case("png") {
            ("image/png", image::ImageFormat::Png, b"acTL")
        } else if ext.eq_ignore_ascii_case("webp") {
            ("image/webp", image::ImageFormat::WebP, b"ANIM")
        } else { return None };
        let data = match &self.resource_root {
            Some(root) => fs::read(root.verify_path(&meta.path)?).ok()?,
            None => fs::read(&meta.path).ok()?,
        };
        if image::guess_format(&data).ok()? != format || data.windows(4).any(|w| w == animation) { return None; }
        let pixels = image::load_from_memory_with_format(&data, format).ok()?.to_rgba8();
        let cached = self.image_cache.lock().unwrap_or_else(|e| e.into_inner()).get(&sprite.parent);
        // Compositing onto transparent black clears hidden RGB at alpha zero.
        if pixels.dimensions() != (meta.width, meta.height)
            || pixels.pixels().any(|p| p[3] == 0 && p.0 != [0; 4])
            || cached.is_some_and(|bitmap| *bitmap != pixels) { return None; }
        Some((data, mime))
    }

    pub(crate) fn sprite_png(&self, name: &str, now_ms: u64) -> Option<Vec<u8>> {
        const MAX_SPRITE_PNG_PIXELS: u64 = (MAX_IMAGE_SIZE as u64) * (MAX_IMAGE_SIZE as u64);
        let sprite = self.sprite(name)?;
        let (w, h) = self.sprite_size(name)?;
        let mut target = GraphicsImage::new(0);
        // Resource images above MAX_IMAGE_SIZE remain usable up to the pixel budget.
        if w <= 0 || h <= 0 {
            return None;
        }
        let pixels = u64::from(w as u32).checked_mul(u64::from(h as u32))?;
        if pixels > MAX_SPRITE_PNG_PIXELS
            || pixels.checked_mul(4).and_then(|bytes| usize::try_from(bytes).ok()).is_none()
        {
            return None;
        }
        target.g_create_from_image(RgbaImage::new(w as u32, h as u32));
        match sprite.draw_plan_with_offset(self, Rect::new(0, 0, w, h), now_ms, false) {
            Some((bitmap, dest, source)) => target.draw(&bitmap, dest, source, None),
            // A resource image that can no longer be loaded (missing, or refused by
            // `ResourceRoot::verify_path`) yields no asset rather than a blank one.
            None if matches!(sprite, Sprite::SpriteF(_)) => return None,
            None => {}
        }
        png(target.canvas.get())
    }

    /// Encodes the current bitmap of a created graphics slot.
    pub fn render_graphics_png(&self, id: i32) -> Option<Vec<u8>> {
        png(self.graphics(id)?.bitmap()?)
    }

    pub fn unload_contents(&mut self) {
        self.const_images.clear();
        self.resource_root = None;
        self.clear_image_cache();
        self.sprites.clear();
        self.unload_graphic_list();
    }

    pub fn unload_graphic_list(&mut self) {
        self.bump_revision();
        self.graphics_epoch = self.graphics.values().map(|image| image.epoch)
            .fold(self.graphics_epoch, u64::max) + 1;
        self.graphics.clear();
        self.tiles.prune();
        self.tiles_dirty = false;
    }

    pub fn load_contents(&mut self, game_dir: impl AsRef<Path>, config: &Config, diag: &mut DiagnosticSink) -> Result<(), EmueraError> {
        self.fonts = crate::FontStore::new(Some(emuera_core::ci_join(game_dir.as_ref(), "font")));
        let root = emuera_core::ci_join(game_dir.as_ref(), "resources");
        if !root.try_exists()? {
            return Ok(());
        }
        // Some volumes (RAM disks) cannot canonicalize; the lexical containment check still applies.
        let canonical = fs::canonicalize(&root).ok();
        let resources = ResourceRoot { dir: root.clone(), canonical };
        let mut paths = Vec::new();
        csv_paths(&root, &mut paths)?;
        let texts = paths
            .iter()
            .map(|path| Ok(decode_era_bytes(&fs::read(path)?, config.use_language)))
            .collect::<Result<Vec<_>, EmueraError>>()?;
        // Probing only image headers avoids eagerly allocating gigabytes of decoded RGBA bitmaps
        // at startup; full pixel decoding runs on demand and is bounded by `image_cache`.
        let mut probed = self.probe_referenced_images(&resources, &paths, &texts);
        for (path, text) in paths.iter().zip(&texts) {
            self.load_csv(&resources, path, text, &mut probed, diag);
        }
        self.resource_root = Some(resources);
        Ok(())
    }

    /// Probes (in parallel) dimensions of every image file the resource CSVs refer to that is not
    /// registered yet, keyed like `const_images`.
    fn probe_referenced_images(
        &self,
        resources: &ResourceRoot,
        paths: &[PathBuf],
        texts: &[String],
    ) -> ProbedImages {
        let mut seen = std::collections::HashSet::new();
        let mut wanted: Vec<(String, PathBuf)> = Vec::new();
        for (path, text) in paths.iter().zip(texts) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with(';') {
                    continue;
                }
                let tokens: Vec<_> = line.split(',').collect();
                let [name, arg2, ..] = tokens.as_slice() else { continue };
                let arg2 = arg2.trim();
                if name.trim().is_empty() || arg2.is_empty() || arg2.eq_ignore_ascii_case("ANIME") || !arg2.contains('.') {
                    continue;
                }
                let Some((parent, rel)) = resources.image_key(path, arg2) else {
                    continue;
                };
                if !self.const_images.contains_key(&parent)
                    && seen.insert(parent.clone())
                    && let Some(resolved) = resources.resolve_image(&rel)
                {
                    wanted.push((parent, resolved));
                }
            }
        }
        let dims = emuera_core::parallel::map_ordered(&wanted, |(_, resolved)| probe_image_dimensions(resolved));
        wanted.into_iter().zip(dims).map(|((parent, resolved), res)| (parent, (resolved, res))).collect()
    }

    fn load_csv(
        &mut self,
        resources: &ResourceRoot,
        path: &Path,
        text: &str,
        probed: &mut ProbedImages,
        diag: &mut DiagnosticSink,
    ) {
        let filename = path.file_name().unwrap_or_default().to_string_lossy();
        let mut current_anime = None;
        let mut duplicate_anime = false;
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let tokens: Vec<_> = line.split(',').collect();
            let [name, arg2, ..] = tokens.as_slice() else { continue };
            let name = name.trim().to_uppercase();
            let arg2 = arg2.trim();
            if name.is_empty() || arg2.is_empty() {
                continue;
            }
            let pos = ScriptPosition::new(filename.as_ref(), (index + 1) as i32);
            let mut warn = |message| diag.warn(message, Some(pos.clone()), WarningLevel::Warn);
            let sprite = if arg2.eq_ignore_ascii_case("ANIME") {
                let Some([w, h]) = numbers(&tokens, 2)
                    .filter(|size| size.iter().all(|d| (1..=MAX_IMAGE_SIZE).contains(d)))
                else {
                    warn(format!("Invalid animation size: {name}"));
                    continue;
                };
                Sprite::SpriteAnime(SpriteAnime::new(w, h))
            } else {
                if !arg2.contains('.') {
                    warn(format!("Image filename lacks an extension: {arg2}"));
                    continue;
                }
                let Some((parent, rel)) = resources.image_key(path, arg2) else {
                    warn(format!("Invalid image path: {arg2}"));
                    continue;
                };
                if let Entry::Vacant(entry) = self.const_images.entry(parent.clone()) {
                    let (resolved, dims) = match probed.remove(&parent) {
                        Some(hit) => hit,
                        None => match resources.resolve_image(&rel) {
                            Some(resolved) => {
                                let dims = probe_image_dimensions(&resolved);
                                (resolved, dims)
                            }
                            None => {
                                warn(format!("Could not load image {arg2}: not found or outside resources directory"));
                                continue;
                            }
                        },
                    };
                    let (width, height) = match dims {
                        Ok(dims) => dims,
                        Err(error) => {
                            warn(format!("Could not load image {arg2}: {error}"));
                            continue;
                        }
                    };
                    if width > MAX_IMAGE_SIZE as u32 || height > MAX_IMAGE_SIZE as u32 {
                        warn(format!("Image dimensions exceed {MAX_IMAGE_SIZE}: {arg2}"));
                    }
                    entry.insert(ConstImageMeta { path: resolved, width, height });
                }
                let meta = &self.const_images[&parent];
                let bounds = Rect::new(
                    0,
                    0,
                    i32::try_from(meta.width).unwrap_or(i32::MAX),
                    i32::try_from(meta.height).unwrap_or(i32::MAX),
                );
                let src_rect = numbers(&tokens, 2).map_or(bounds, |[x, y, w, h]| Rect::new(x, y, w, h));
                // C# parity (`AppContents.cs`): the rectangle must overlap the image but keeps
                // its declared size.
                if src_rect.intersection(bounds).is_none() {
                    warn(format!("Invalid sprite rectangle: {name}"));
                    continue;
                }
                let [x, y] = numbers(&tokens, 6).unwrap_or_default();
                let delay = match tokens.get(8).map(|value| value.trim().parse::<i32>()) {
                    Some(Ok(delay)) if delay <= 0 => {
                        warn(format!("Invalid frame delay: {name}"));
                        continue;
                    }
                    Some(Ok(delay)) => delay,
                    Some(Err(_)) => 1,
                    None => 1000,
                };
                if current_anime.as_ref() == Some(&name) {
                    if !duplicate_anime && let Some(Sprite::SpriteAnime(anime)) = self.sprites.get_mut(&name) {
                        anime.add_frame(SpriteSource::File(parent), src_rect, (x, y), delay);
                    }
                    continue;
                }
                Sprite::SpriteF(SpriteF {
                    parent, src_rect, dest_base_size: (src_rect.w, src_rect.h), dest_base_pos: (x, y),
                })
            };
            let is_anime = matches!(sprite, Sprite::SpriteAnime(_));
            current_anime = is_anime.then(|| name.clone());
            duplicate_anime = false;
            match self.sprites.entry(name) {
                Entry::Vacant(entry) => { entry.insert(sprite); }
                Entry::Occupied(entry) => {
                    // A duplicate declaration consumes its own continuation lines.
                    duplicate_anime = is_anime;
                    diag.warn(format!("Duplicate sprite: {}", entry.key()), Some(pos), WarningLevel::Info);
                }
            }
        }
    }
}

/// The game's `resources/` folder, which every image named by a resource CSV must stay inside.
#[derive(Debug)]
pub(crate) struct ResourceRoot {
    pub(crate) dir: PathBuf,
    pub(crate) canonical: Option<PathBuf>,
}

impl ResourceRoot {
    /// `const_images` key (upper-cased path) and the path relative to the root for an image named
    /// in `csv_path`. `None` for absolute paths and for `..` that climbs above the root. No file
    /// system access: variants list the same sheet for thousands of sprites.
    fn image_key(&self, csv_path: &Path, name: &str) -> Option<(String, PathBuf)> {
        let normalized = name.replace('\\', std::path::MAIN_SEPARATOR_STR);
        let candidate = Path::new(&normalized);
        let csv_dir = csv_path.parent()?.strip_prefix(&self.dir).ok()?;
        let mut rel = csv_dir.to_path_buf();
        for component in candidate.components() {
            match component {
                // Reject drive-letter prefixes (`C:foo`) on Unix hosts too.
                Component::Normal(part) if !part.to_string_lossy().contains(':') => rel.push(part),
                Component::CurDir => {}
                Component::ParentDir if rel.pop() => {}
                _ => return None,
            }
        }
        if rel.as_os_str().is_empty() {
            return None;
        }
        let key = self.dir.join(&rel).to_string_lossy().to_uppercase();
        Some((key, rel))
    }

    /// The file for [`Self::image_key`]'s result, resolved case-insensitively. `None` if it is
    /// missing or a symlink / junction leads outside the root.
    fn resolve_image(&self, rel: &Path) -> Option<PathBuf> {
        let candidate = emuera_core::ci_path(&self.dir, rel);
        // Keep the path under `self.dir` (not the canonical one) so later lazy loads can
        // re-run `verify_path` on it.
        self.verify_path(&candidate)?;
        Some(candidate)
    }

    /// Re-checks a path lexically under `self.dir` right before it is opened: every component
    /// below the root must be a plain name and neither a symlink nor a junction, the final one a
    /// regular file, and (when the root could be canonicalized) the canonical path must stay
    /// inside the root. Returns the path to open, or `None` to refuse it.
    pub(crate) fn verify_path(&self, path: &Path) -> Option<PathBuf> {
        let rel = path.strip_prefix(&self.dir).ok()?;
        let mut cur = self.dir.clone();
        let mut any = false;
        for component in rel.components() {
            let Component::Normal(part) = component else { return None };
            cur.push(part);
            any = true;
            let meta = fs::symlink_metadata(&cur).ok()?;
            if meta.file_type().is_symlink() {
                return None;
            }
            #[cfg(windows)]
            {
                // Windows 11 OneDrive Files On-Demand sets FILE_ATTRIBUTE_REPARSE_POINT
                // (IO_REPARSE_TAG_CLOUD) on ordinary synced files and folders, so rejecting every
                // reparse point would break games stored in OneDrive. When the root could be
                // canonicalized, `fs::canonicalize(&cur)` below resolves any NTFS junction and the
                // `canon.starts_with(root)` check blocks escapes outside `resources/`. Without a
                // canonical root (e.g. a RAM-disk fallback) reject reparse points conservatively so
                // junctions cannot be followed.
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                if self.canonical.is_none() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return None;
                }
            }
        }
        if !any || !fs::symlink_metadata(&cur).ok()?.is_file() {
            return None;
        }
        if let Some(root) = &self.canonical {
            let canon = fs::canonicalize(&cur).ok()?;
            if !canon.starts_with(root) {
                return None;
            }
            return Some(canon);
        }
        Some(cur)
    }
}

fn probe_image_dimensions(path: &Path) -> image::ImageResult<(u32, u32)> {
    image::ImageReader::open(path)?.with_guessed_format()?.into_dimensions()
}

fn numbers<const N: usize>(tokens: &[&str], first: usize) -> Option<[i32; N]> {
    let mut values = [0; N];
    for (out, token) in values.iter_mut().zip(tokens.get(first..first + N)?) {
        *out = token.trim().parse().ok()?;
    }
    Some(values)
}

fn csv_paths(dir: &Path, paths: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            subdirs.push(path);
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("csv")) {
            files.push(path);
        }
    }
    let key = |p: &Path| p.to_string_lossy().to_lowercase();
    files.sort_by_key(|a| key(a));
    subdirs.sort_by_key(|a| key(a));
    paths.extend(files);
    for sub in subdirs {
        csv_paths(&sub, paths)?;
    }
    Ok(())
}

#[cfg(test)]
mod cache_budget_tests {
    use super::*;

    #[test]
    fn lookup_matches_unicode_uppercase_for_all_accessors() {
        for name in ["", "sprite", "sPrItE", "\u{ff41}", "\u{df}", "s\u{df}a", &"aB".repeat(300)] {
            let mut store = ContentStore::default();
            store.insert_sprite(name, Sprite::SpriteAnime(SpriteAnime::new(3, 4)));
            for query in [name.to_owned(), name.to_lowercase(), name.to_uppercase(), format!("{name}!")] {
                let expected = store.sprites.get(&query.to_uppercase()).map(Sprite::size);
                assert_eq!(store.sprite(&query).map(Sprite::size), expected);
                assert_eq!(store.sprite_mut(&query).map(|s| s.size()), expected);
                assert_eq!(store.sprite_dispose(&query), expected.is_some());
                store.insert_sprite(name, Sprite::SpriteAnime(SpriteAnime::new(3, 4)));
            }
        }
    }

    #[test]
    fn encoded_lru_enforces_both_limits_and_drops_stale_revisions() {
        let mut store = ContentStore::default();
        let entry = |name: String, size| EncodedSprite { name, revision: 0, mime: "image/png", bytes: vec![0; size] };
        for i in 0..1024 { store.encoded.insert(entry(i.to_string(), 1)); }
        assert!(store.encoded.get("0", 0).is_some());
        store.encoded.insert(entry("extra".into(), 1));
        assert!(store.encoded.get("1", 0).is_none());
        assert!(store.encoded.get("0", 1).is_none());
        store.encoded.insert(entry("large".into(), 64 * 1024 * 1024));
        assert_eq!(store.encoded.entries.len(), 1);
        store.graphics_mut(1);
        assert_eq!(store.encoded.bytes, 0);
        store.encoded.insert(entry("again".into(), 1));
        store.unload_graphic_list();
        assert!(store.encoded.entries.is_empty());
        store.encoded.insert(entry("again".into(), 1));
        store.unload_contents();
        assert!(store.encoded.entries.is_empty());
    }

    #[test]
    fn lowering_budget_evicts_lru_and_oversized_images_are_not_retained() {
        let store = ContentStore::default();
        assert_eq!(store.image_cache_limit(), 128 * 1024 * 1024);
        let insert = |key: &str, width| {
            store.image_cache.lock().unwrap().insert(key.into(), Arc::new(RgbaImage::new(width, 1)));
        };
        insert("a", 1);
        insert("b", 1);
        insert("c", 1);
        let a = store.image_cache.lock().unwrap().get("a").unwrap();
        store.set_image_cache_limit(8);
        assert_eq!(store.image_cache_bytes(), 8);
        assert!(!store.image_cache.lock().unwrap().entries.contains_key("b"));
        insert("oversized", 3);
        assert_eq!(store.image_cache_bytes(), 8);
        insert("d", 1);
        assert!(!store.image_cache.lock().unwrap().entries.contains_key("c"));
        assert!(store.image_cache.lock().unwrap().entries.contains_key("a"));
        store.clear_image_cache();
        assert_eq!(store.image_cache_bytes(), 0);
        assert_eq!(a.width(), 1);
        assert_eq!(store.image_cache_limit(), 8);
        insert("e", 1);
        store.set_image_cache_limit(0);
        insert("f", 1);
        assert_eq!(store.image_cache_bytes(), 0);
    }
}
