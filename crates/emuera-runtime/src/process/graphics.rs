use super::*;

pub(super) fn graphics_id(value: i64) -> Result<i32, EmueraError> {
    if value < 0 {
        return Err(EmueraError::code(format!("GraphicsIDに負の値({value})が指定されました")));
    }
    i32::try_from(value).map_err(|_| EmueraError::code(format!("GraphicsIDの値({value})が大きすぎます")))
}

pub(super) fn coordinate(value: i64) -> Result<i32, EmueraError> {
    i32::try_from(value).map_err(|_| EmueraError::code(format!("Coordinate out of range: {value}")))
}

pub(super) fn graphics_rect(x: i64, y: i64, w: i64, h: i64) -> Result<emuera_content::Rect, EmueraError> {
    if w == 0 || h == 0 {
        return Err(EmueraError::code("Graphics rectangle must have nonzero dimensions"));
    }
    Ok(emuera_content::Rect::new(coordinate(x)?, coordinate(y)?, coordinate(w)?, coordinate(h)?))
}

pub(super) fn image_size(value: i64) -> Result<i32, EmueraError> {
    if !(1..=i64::from(emuera_content::MAX_IMAGE_SIZE)).contains(&value) {
        return Err(EmueraError::code(format!("Image dimension out of range: {value}")));
    }
    Ok(value as i32)
}

pub(super) fn argb(value: i64) -> Result<u32, EmueraError> {
    u32::try_from(value)
        .map_err(|_| EmueraError::code(format!("ColorARGB引数に不適切な値(0x{value:08X})が指定されました")))
}

pub(super) fn graphics_size(contents: &ContentStore, id: i32) -> Option<(i32, i32)> {
    contents.graphics(id)?.size().map(|(w, h)| (w as i32, h as i32))
}

pub(super) fn in_image(x: i32, y: i32, (w, h): (i32, i32)) -> bool {
    (0..w).contains(&x) && (0..h).contains(&y)
}

pub(super) fn sprite_position(sprite: &mut emuera_content::Sprite) -> &mut (i32, i32) {
    use emuera_content::Sprite::*;
    match sprite {
        SpriteF(sprite) => &mut sprite.dest_base_pos,
        SpriteG(sprite) => &mut sprite.dest_base_pos,
        SpriteAnime(sprite) => &mut sprite.dest_base_pos,
    }
}

impl RuntimeMethodInvoker<'_> {
    pub(super) fn execute_graphics(&mut self, call: GraphicsCall, env: &EvalEnv<'_>) -> Result<i64, EmueraError> {
        use emuera_content::{Rect, Sprite, SpriteAnime as Animation, SpriteG, SpriteSource, load_image_from_path};
        use GraphicsCall::*;

        if env.config.text_drawing_mode == emuera_core::TextDrawingMode::WinApi
            && !matches!(call, CbgClear | CbgRemoveRange { .. } | CbgClearButton | CbgRemoveBMap |
                CbgSetSprite { .. } | SpriteCreated { .. } | SpriteWidth { .. } | SpriteHeight { .. } |
                SpritePosX { .. } | SpritePosY { .. } | SpriteMove { .. } | SpriteSetPos { .. } |
                SpriteGetColor { .. } | SpriteDispose { .. })
        {
            return Err(EmueraError::code("Graphics method unavailable in WINAPI drawing mode"));
        }

        let save_base = self.save_dir.unwrap_or(self.game_dir);
        let contents = &mut *self.contents;
        match call {
            // ---------------- EM+EE Phase 5 drawing / queries
            GDrawText { id, text, x, y } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                let (x, y) = (coordinate(x)?, coordinate(y)?);
                let image = contents.graphics(id).expect("created graphics");
                let (name, size) = image.font.clone()
                    .unwrap_or_else(|| (env.config.font_name.clone(), env.config.font_size));
                let style = image.font_style;
                let pen = image.pen;
                let color = image.brush.unwrap_or(0xff00_0000 | env.config.fore_color.to_packed_i64() as u32);
                let Some(font) = contents.fonts.resolve(&name) else { return Ok(0) };
                if let Some(bitmap) = contents.graphics_mut(id).bitmap_mut() {
                    let outline = pen.map(|(c, w)| (c, i64::from(w)));
                    emuera_content::draw_text_outlined(bitmap, &font, &text, x, y, size as f32, style, color, outline);
                }
                Ok(1)
            }
            GDrawLine { id, x0, y0, x1, y1 } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                let (x0, y0, x1, y1) = (coordinate(x0)?, coordinate(y0)?, coordinate(x1)?, coordinate(y1)?);
                let image = contents.graphics_mut(id);
                let (color, width) = image.pen.unwrap_or((0xff00_0000 | env.config.fore_color.to_packed_i64() as u32, 1));
                let (dash, cap) = image.dash;
                if let Some(bitmap) = image.bitmap_mut() {
                    emuera_content::draw_line(bitmap, x0, y0, x1, y1, color, width, dash, cap);
                }
                Ok(1)
            }
            GDashStyle { id, style, cap } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                contents.graphics_mut(id).dash = (i32::try_from(style).unwrap_or(0), i32::try_from(cap).unwrap_or(0));
                Ok(1)
            }
            GDrawGWithRotate { id, src_id, angle, x, y } => {
                let (id, src_id) = (graphics_id(id)?, graphics_id(src_id)?);
                let Some((w, h)) = graphics_size(contents, id) else { return Ok(0) };
                let Some(src) = contents.graphics(src_id).and_then(|g| g.bitmap()).cloned() else { return Ok(0) };
                let cx = x.map_or(f64::from(w) / 2.0, |v| v as f64);
                let cy = y.map_or(f64::from(h) / 2.0, |v| v as f64);
                if let Some(bitmap) = contents.graphics_mut(id).bitmap_mut() {
                    emuera_content::draw_rotated(bitmap, &src, angle as f64, cx, cy);
                }
                Ok(1)
            }
            GGetFontSize { id } | GGetFontStyle { id } | GGetPen { id } | GGetPenWidth { id } | GGetBrush { id } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                let image = contents.graphics(id).expect("created graphics");
                let fore = 0xff00_0000 | env.config.fore_color.to_packed_i64() as u32;
                let back = 0xff00_0000 | env.config.back_color.to_packed_i64() as u32;
                Ok(match call {
                    GGetFontSize { .. } => image.font.as_ref().map_or(0, |f| i64::from(f.1)),
                    GGetFontStyle { .. } => i64::from(image.font_style),
                    GGetPen { .. } => i64::from(image.pen.map_or(fore, |p| p.0)),
                    GGetPenWidth { .. } => i64::from(image.pen.map_or(1, |p| p.1)),
                    _ => i64::from(image.brush.unwrap_or(back)),
                })
            }
            GTextSize { text, font, size, style, height } => {
                let Some(font) = contents.fonts.resolve(&font) else { return Ok(0) };
                let (w, h) = emuera_content::measure_text(&font, &text, size.clamp(1, 4096) as f32, (style & 0xF) as i32);
                Ok(i64::from(if height { h } else { w }))
            }
            SpriteDisposeAll { include_csv } => Ok(contents.sprite_dispose_all(include_csv) as i64),
            GCreated { id } | GWidth { id } | GHeight { id } => {
                let Some((w, h)) = graphics_size(contents, graphics_id(id)?) else { return Ok(0) };
                Ok(match call { GWidth { .. } => i64::from(w), GHeight { .. } => i64::from(h), _ => 1 })
            }
            GCreate { id, width, height } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_some() { return Ok(0) }
                contents.graphics_mut(id).g_create(image_size(width)?, image_size(height)?)?;
                Ok(1)
            }
            GCreateFromFile { id, path } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_some() { return Ok(0) }
                let Ok(image) = load_image_from_path(emuera_core::ci_join(self.game_dir, "resources").join(path)) else { return Ok(0) };
                if image_size(i64::from(image.width())).is_err() || image_size(i64::from(image.height())).is_err() {
                    return Ok(0);
                }
                contents.graphics_mut(id).g_create_from_image(image);
                Ok(1)
            }
            GDispose { id } => {
                let id = graphics_id(id)?;
                if graphics_size(contents, id).is_none() { return Ok(0) }
                contents.graphics_mut(id).g_dispose();
                Ok(1)
            }
            GGetColor { id, x, y } => {
                let id = graphics_id(id)?;
                let Some(size) = graphics_size(contents, id) else { return Ok(-1) };
                let (x, y) = (coordinate(x)?, coordinate(y)?);
                if !in_image(x, y, size) { return Ok(-1) }
                Ok(i64::from(contents.graphics(id).expect("created graphics").g_get_color(x, y)))
            }
            GClear { id, .. } | GFillRectangle { id, .. } | GSetColor { id, .. } |
            GSetBrush { id, .. } | GSetFont { id, .. } | GSetPen { id, .. } => {
                let id = graphics_id(id)?;
                // C# GCLEAR reads its color before checking that the image exists.
                if let GClear { argb: color, .. } = call { argb(color)?; }
                let Some(size) = graphics_size(contents, id) else { return Ok(0) };
                let image = contents.graphics_mut(id);
                match call {
                    GClear { argb: color, .. } => image.g_clear(argb(color)?),
                    GFillRectangle { x, y, w, h, .. } => image.g_fill_rectangle(
                        graphics_rect(x, y, w, h)?, 0xff00_0000 | env.config.back_color.to_packed_i64() as u32,
                    ),
                    GSetColor { argb: color, x, y, .. } => {
                        let color = argb(color)?;
                        let (x, y) = (coordinate(x)?, coordinate(y)?);
                        if !in_image(x, y, size) { return Ok(0) }
                        image.g_set_color(color, x, y);
                    }
                    GSetBrush { argb: color, .. } => image.brush = Some(argb(color)?),
                    GSetFont { name, size, style, .. } => {
                        let Ok(size) = i32::try_from(size) else { return Ok(0) };
                        if size <= 0 { return Ok(0) }
                        image.font = Some((name, size));
                        image.font_style = i32::try_from(style).unwrap_or(0) & 0xF;
                    }
                    GSetPen { argb: color, width, .. } => image.pen = Some((argb(color)?, coordinate(width)?)),
                    _ => unreachable!(),
                }
                Ok(1)
            }
            GDrawSprite { id, name, x, y, size, color_matrix } => {
                let id = graphics_id(id)?;
                let Some((w, h)) = contents.sprite_size(&name) else { return Ok(0) };
                if graphics_size(contents, id).is_none() { return Ok(0) }
                let dest = match size {
                    Some((w, h)) => graphics_rect(x, y, w, h)?,
                    None => Rect::new(coordinate(x)?, coordinate(y)?, w, h),
                };
                contents.draw_sprite(id, &name, dest, color_matrix.as_ref(), self.anime_start.elapsed().as_millis() as u64);
                Ok(1)
            }
            GDrawG { id, src_id, dest_x, dest_y, dest_w, dest_h, src_x, src_y, src_w, src_h, color_matrix } => {
                let (id, src_id) = (graphics_id(id)?, graphics_id(src_id)?);
                if graphics_size(contents, id).is_none() || graphics_size(contents, src_id).is_none() {
                    return Ok(0);
                }
                let dest = graphics_rect(dest_x, dest_y, dest_w, dest_h)?;
                let src = graphics_rect(src_x, src_y, src_w, src_h)?;
                contents.draw_graphics(id, src_id, dest, src, color_matrix.as_ref());
                Ok(1)
            }
            GDrawGWithMask { id, src_id, mask_id, dest_x, dest_y } => {
                let (id, src_id, mask_id) = (graphics_id(id)?, graphics_id(src_id)?, graphics_id(mask_id)?);
                let Some((dw, dh)) = graphics_size(contents, id) else { return Ok(0) };
                let Some((sw, sh)) = graphics_size(contents, src_id) else { return Ok(0) };
                let (x, y) = (coordinate(dest_x)?, coordinate(dest_y)?);
                if graphics_size(contents, mask_id) != Some((sw, sh))
                    || x < 0 || y < 0 || x > dw - sw || y > dh - sh
                {
                    return Ok(0);
                }
                contents.draw_graphics_with_mask(id, src_id, mask_id, x, y);
                Ok(1)
            }
            GSave { id, file_no } | GLoad { id, file_no } => {
                let id = graphics_id(id)?;
                if !(0..=i64::from(i32::MAX)).contains(&file_no) { return Ok(0) }
                let saving = matches!(call, GSave { .. });
                if graphics_size(contents, id).is_some() != saving { return Ok(0) }
                let dir = save_load::resolve_sav_dir(save_base, env.config);
                let path = dir.join(format!("img{file_no:04}.png"));
                if saving {
                    let saved = std::fs::create_dir_all(dir).is_ok()
                        && contents.graphics(id).expect("created graphics").g_save_png(path).is_ok();
                    return Ok(i64::from(saved));
                }
                let Ok(image) = load_image_from_path(path) else { return Ok(0) };
                if image_size(i64::from(image.width())).is_err() || image_size(i64::from(image.height())).is_err() {
                    return Ok(0);
                }
                contents.graphics_mut(id).g_create_from_image(image);
                Ok(1)
            }
            SpriteCreate { name, gid, rect } => {
                if name.is_empty() || contents.sprite_size(&name).is_some() { return Ok(0) }
                let gid = graphics_id(gid)?;
                let Some((w, h)) = graphics_size(contents, gid) else { return Ok(0) };
                let rect = match rect {
                    Some((x, y, rw, rh)) => {
                        let rect = graphics_rect(x, y, rw, rh)?;
                        // M1 parity: Creator.Method.cs:3465 checks only the far edge (X+W, Y+H) in [0, size].
                        if !end_fits(x, rw, w) || !end_fits(y, rh, h) {
                            return Err(EmueraError::code("Sprite rectangle outside graphics image"));
                        }
                        rect
                    }
                    None => Rect::new(0, 0, w, h),
                };
                let sprite = SpriteG::new(contents.graphics(gid).expect("created graphics"), rect);
                contents.insert_sprite(&name, Sprite::SpriteG(sprite));
                Ok(1)
            }
            SpriteCreated { name } => Ok(i64::from(contents.sprite_size(&name).is_some())),
            SpriteDispose { name } => Ok(i64::from(
                contents.sprite_size(&name).is_some() && contents.sprite_dispose(&name),
            )),
            SpriteWidth { ref name } | SpriteHeight { ref name } => {
                let (w, h) = contents.sprite_size(name).unwrap_or_default();
                Ok(i64::from(if matches!(call, SpriteWidth { .. }) { w } else { h }))
            }
            SpritePosX { ref name } | SpritePosY { ref name } => {
                if contents.sprite_size(name).is_none() { return Ok(0) }
                let (x, y) = *sprite_position(contents.sprite_mut(name).expect("created sprite"));
                Ok(i64::from(if matches!(call, SpritePosX { .. }) { x } else { y }))
            }
            SpriteMove { ref name, x, y } | SpriteSetPos { ref name, x, y } => {
                if contents.sprite_size(name).is_none() { return Ok(0) }
                let (x, y) = (coordinate(x)?, coordinate(y)?);
                let pos = sprite_position(contents.sprite_mut(name).expect("created sprite"));
                *pos = if matches!(call, SpriteMove { .. }) {
                    (pos.0.wrapping_add(x), pos.1.wrapping_add(y))
                } else { (x, y) };
                Ok(1)
            }
            SpriteGetColor { name, x, y } => {
                let Some(size) = contents.sprite_size(&name) else { return Ok(-1) };
                let (x, y) = (coordinate(x)?, coordinate(y)?);
                if !in_image(x, y, size) { return Ok(-1) }
                contents.sprite_get_color(&name, x, y).map(i64::from)
            }
            SpriteAnimeCreate { name, width, height } => {
                if name.is_empty() || contents.sprite_size(&name).is_some() { return Ok(0) }
                contents.insert_sprite(&name, Sprite::SpriteAnime(Animation::new(image_size(width)?, image_size(height)?)));
                Ok(1)
            }
            SpriteAnimeAddFrame { name, gid, x, y, w, h, offset_x, offset_y, delay } => {
                let gid = graphics_id(gid)?;
                let Some((gw, gh)) = graphics_size(contents, gid) else { return Ok(0) };
                if w <= 0 || h <= 0 || !fits_axis(x, w, gw) || !fits_axis(y, h, gh)
                    || !(1..=i64::from(i32::MAX)).contains(&delay)
                { return Ok(0) }
                let epoch = contents.graphics(gid).expect("created graphics").epoch;
                let Some(Sprite::SpriteAnime(sprite)) = contents.sprite_mut(&name) else { return Ok(0) };
                sprite.add_frame(SpriteSource::Graphics { id: gid, epoch },
                    graphics_rect(x, y, w, h)?, (coordinate(offset_x)?, coordinate(offset_y)?), delay as i32);
                Ok(1)
            }
            CbgSetG { .. } | CbgSetSprite { .. } | CbgSetBMapG { .. } | CbgSetButtonSprite { .. } |
            CbgClear | CbgClearButton | CbgRemoveRange { .. } | CbgRemoveBMap => self.execute_cbg(call),
        }
    }

    pub(super) fn execute_cbg(&mut self, call: GraphicsCall) -> Result<i64, EmueraError> {
        use GraphicsCall::*;
        let cbg = &mut *self.cbg;
        let contents = &*self.contents;
        match call {
            CbgClear => cbg.clear(),
            CbgClearButton => cbg.clear_button(),
            CbgRemoveRange { zmin, zmax } => cbg.clear_range(zmin as i32, zmax as i32),
            CbgRemoveBMap => cbg.clear_bmap(),
            CbgSetBMapG { gid } => {
                let gid = graphics_id(gid)?;
                let Some(g) = contents.graphics(gid).filter(|g| g.is_created()) else { return Ok(0) };
                cbg.set_button_map_with_epoch(gid, g.epoch);
            }
            CbgSetG { gid, x, y, zdepth } => {
                let gid = graphics_id(gid)?;
                let Some(g) = contents.graphics(gid).filter(|g| g.is_created()) else { return Ok(0) };
                cbg.set_graphics_with_epoch(gid, Some(g.epoch), coordinate(x)?, coordinate(y)?, coordinate(zdepth)?)?;
            }
            CbgSetSprite { name, x, y, zdepth } => {
                if contents.sprite_size(&name).is_none() { return Ok(0) }
                cbg.set_sprite(&name, coordinate(x)?, coordinate(y)?, coordinate(zdepth)?)?;
            }
            CbgSetButtonSprite { button, img_n, img_b, x, y, zdepth, tooltip } => {
                if !(0..=0xff_ffff).contains(&button) { return Ok(0) }
                let (x, y, zdepth) = (coordinate(x)?, coordinate(y)?, coordinate(zdepth)?);
                if zdepth == 0 { return Err(EmueraError::code("CBG zdepth 0 is reserved for text")) }
                let normal = contents.sprite_size(&img_n).map(|_| img_n.as_str());
                let highlighted = contents.sprite_size(&img_b).map(|_| img_b.as_str());
                cbg.set_button_sprite(button as i32, normal, highlighted, x, y, zdepth, tooltip.as_deref())?;
            }
            _ => unreachable!(),
        }
        self.cbg_events.push(cbg_view(cbg, contents));
        Ok(1)
    }
}

pub(super) fn fits_axis(start: i64, length: i64, size: i32) -> bool {
    let bounds = 0..=i64::from(size);
    bounds.contains(&start) && start.checked_add(length).is_some_and(|end| bounds.contains(&end))
}

pub(super) fn end_fits(start: i64, length: i64, size: i32) -> bool {
    let bounds = 0..=i64::from(size);
    start.checked_add(length).is_some_and(|end| bounds.contains(&end))
}

pub(super) fn cbg_view(cbg: &CbgState, contents: &ContentStore) -> CbgViewSnapshot {
    use emuera_console::{CbgLayerKind, CbgLayerView};
    let layers = cbg.entries().iter().filter(|entry| entry.zdepth != 0).map(|entry| {
        let (kind, size, dest_base_pos) = if let Some(id) = entry.graphics_id {
            let size = contents
                .graphics(id)
                .filter(|g| g.is_created() && entry.graphics_epoch.is_none_or(|e| g.epoch == e))
                .and_then(|g| g.size())
                .map(|(w, h)| (w as i32, h as i32));
            (CbgLayerKind::Graphics { id }, size, (0, 0))
        } else {
            let name = entry.sprite.clone().unwrap_or_default();
            let size = contents.sprite_base_size(&name)
                .or_else(|| contents.sprite_base_size(entry.highlighted_sprite.as_deref()?));
            let pos = contents.sprite_pos(&name).unwrap_or((0, 0));
            (CbgLayerKind::Sprite { name, button_name: entry.highlighted_sprite.clone() }, size, pos)
        };
        let (width, height) = size.unwrap_or_default();
        CbgLayerView {
            kind, x: entry.x, y: entry.y, dest_base_pos, zdepth: entry.zdepth,
            is_button: entry.button.is_some(), button_value: entry.button.unwrap_or_default(),
            tooltip: entry.tooltip.clone(), width, height,
        }
    }).collect();
    CbgViewSnapshot { layers, has_button_map: cbg.has_active_button_map(contents) }
}
