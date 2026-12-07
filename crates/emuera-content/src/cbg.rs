use std::cmp::Reverse;

use emuera_core::EmueraError;
use serde::{Deserialize, Serialize};

use crate::ContentStore;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CbgEntry {
    pub x: i32,
    pub y: i32,
    pub zdepth: i32,
    pub graphics_id: Option<i32>,
    #[serde(default)]
    pub graphics_epoch: Option<u64>,
    pub sprite: Option<String>,
    pub button: Option<i32>,
    pub highlighted_sprite: Option<String>,
    pub tooltip: Option<String>,
}

impl CbgEntry {
    fn new(x: i32, y: i32, zdepth: i32) -> Self {
        Self {
            x, y, zdepth,
            graphics_id: None,
            graphics_epoch: None,
            sprite: None,
            button: None,
            highlighted_sprite: None,
            tooltip: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CbgState {
    entries: Vec<CbgEntry>,
    button_map: Option<i32>,
    #[serde(default)]
    button_map_epoch: Option<u64>,
}

pub type CbgImages = (Option<Vec<u8>>, Option<Vec<u8>>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CbgSnapshot {
    pub entries: Vec<CbgEntry>,
    pub button_map: Option<i32>,
    /// PNGs in entry order, including the optional highlighted image for each button.
    pub images: Vec<CbgImages>,
}

impl Default for CbgState {
    fn default() -> Self {
        Self { entries: vec![CbgEntry::new(0, 0, 0)], button_map: None, button_map_epoch: None }
    }
}

impl CbgState {
    pub fn entries(&self) -> &[CbgEntry] {
        &self.entries
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn clear_range(&mut self, zmin: i32, zmax: i32) {
        self.entries.retain(|entry| entry.zdepth == 0 || !(zmin..=zmax).contains(&entry.zdepth));
    }

    pub fn clear_button(&mut self) {
        self.entries.retain(|entry| entry.button.is_none());
        self.clear_bmap();
    }

    pub fn clear_bmap(&mut self) {
        self.button_map = None;
        self.button_map_epoch = None;
    }

    pub fn set_graphics(&mut self, g_id: i32, x: i32, y: i32, z: i32) -> Result<(), EmueraError> {
        self.set_graphics_with_epoch(g_id, None, x, y, z)
    }

    pub fn set_graphics_with_epoch(
        &mut self,
        g_id: i32,
        epoch: Option<u64>,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<(), EmueraError> {
        let mut entry = CbgEntry::new(x, y, z);
        entry.graphics_id = Some(g_id);
        entry.graphics_epoch = epoch;
        self.insert(entry)
    }

    pub fn set_sprite(&mut self, name: &str, x: i32, y: i32, z: i32) -> Result<(), EmueraError> {
        let mut entry = CbgEntry::new(x, y, z);
        entry.sprite = Some(name.to_uppercase());
        self.insert(entry)
    }

    pub fn set_button_map(&mut self, g_id: i32) -> bool {
        let changed = self.button_map != Some(g_id) || self.button_map_epoch.is_some();
        self.button_map = Some(g_id);
        self.button_map_epoch = None;
        changed
    }

    pub fn set_button_map_with_epoch(&mut self, g_id: i32, epoch: u64) -> bool {
        let changed = self.button_map != Some(g_id) || self.button_map_epoch != Some(epoch);
        self.button_map = Some(g_id);
        self.button_map_epoch = Some(epoch);
        changed
    }

    pub fn has_active_button_map(&self, content: &ContentStore) -> bool {
        let Some(id) = self.button_map else { return false };
        content
            .graphics(id)
            .filter(|g| self.button_map_epoch.is_none_or(|e| g.epoch == e))
            .is_some_and(|g| g.is_created())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_button_sprite(&mut self, btn: i32, img_n: Option<&str>, img_b: Option<&str>, x: i32, y: i32, z: i32, tooltip: Option<&str>) -> Result<(), EmueraError> {
        let mut entry = CbgEntry::new(x, y, z);
        entry.button = Some(btn);
        entry.sprite = img_n.map(str::to_uppercase);
        entry.highlighted_sprite = img_b.map(str::to_uppercase);
        entry.tooltip = tooltip.map(str::to_owned);
        self.insert(entry)
    }

    fn insert(&mut self, entry: CbgEntry) -> Result<(), EmueraError> {
        if entry.zdepth == 0 {
            return Err(EmueraError::code("CBG zdepth 0 is reserved for text"));
        }
        let index = self.entries.partition_point(|existing| Reverse(existing.zdepth) <= Reverse(entry.zdepth));
        self.entries.insert(index, entry);
        Ok(())
    }

    pub fn hit_test(&self, mouse_x: i32, mouse_y: i32, client_height: i32, content: &ContentStore) -> Option<i32> {
        let bitmap = content
            .graphics(self.button_map?)
            .filter(|g| self.button_map_epoch.is_none_or(|e| g.epoch == e))?
            .bitmap()?;
        let y = i64::from(mouse_y) - i64::from(client_height) + i64::from(bitmap.height());
        let argb = crate::image_ops::get_color(bitmap, i64::from(mouse_x), y);
        (argb >> 24 == 255).then_some((argb & 0x00ff_ffff) as i32)
    }

    pub fn snapshot(&self, content: &ContentStore, now_ms: u64) -> CbgSnapshot {
        let images = self.entries.iter().map(|entry| {
            let normal = match entry.graphics_id {
                Some(id) => content
                    .graphics(id)
                    .filter(|g| entry.graphics_epoch.is_none_or(|e| g.epoch == e))
                    .and_then(|_| content.render_graphics_png(id)),
                None => entry.sprite.as_deref().and_then(|name| content.sprite_png(name, now_ms)),
            };
            let highlighted = entry.highlighted_sprite.as_deref()
                .and_then(|name| content.sprite_png(name, now_ms));
            (normal, highlighted)
        }).collect();
        let button_map = self.button_map.filter(|_| self.has_active_button_map(content));
        CbgSnapshot { entries: self.entries.clone(), button_map, images }
    }
}
