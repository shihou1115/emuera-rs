use std::{fs, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};

use emuera_core::{Config, DiagnosticSink};
use image::{ImageFormat, Rgba, RgbaImage};

use super::*;

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target");
        let path = base.join(format!("content-test-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn read_png(bytes: Vec<u8>) -> RgbaImage {
    image::load_from_memory_with_format(&bytes, ImageFormat::Png).unwrap().to_rgba8()
}

#[test]
fn csv_filters_extensions_and_preserves_duplicate_animation() {
    let dir = TestDir::new();
    let root = dir.0.join("resources").join("sub");
    fs::create_dir_all(&root).unwrap();
    RgbaImage::from_fn(2, 1, |x, _| Rgba([x as u8 * 255, 0, 0, 255]))
        .save(root.join("base.png")).unwrap();
    fs::write(root.join("ignore.csvX"), "SKIP,base.png").unwrap();
    fs::write(root.join("sprites.CSV"), concat!(
        "still,base.png,0,0,1,1\n",
        "still,base.png,1,0,1,1\n",
        "walk,ANIME,2,1\n",
        "walk,base.png,0,0,1,1,0,0,10\n",
        "walk,base.png,1,0,1,1,1,0,10\n",
        "walk,ANIME,1,1\n",
        "walk,base.png,1,0,1,1,0,0,10\n",
    )).unwrap();
    let mut store = ContentStore::default();
    let mut diag = DiagnosticSink::default();
    store.load_contents(&dir.0, &Config::default(), &mut diag).unwrap();
    assert_eq!(diag.warnings().len(), 2);
    assert_eq!(store.sprite_size("skip"), None);
    assert_eq!(store.sprite_size("WALK"), Some((2, 1)));
    assert_eq!(store.sprite_get_color("still", 0, 0).unwrap(), 0xff000000);
    assert_eq!(store.sprite_get_color("still", 1, 0).unwrap(), 0xffff0000);
    assert_eq!(store.sprite_get_color("still", 2, 0).unwrap(), 0);
    assert!(store.sprite_get_color("walk", 0, 0).is_err());
    let first = read_png(store.render_sprite_png("walk", 100).unwrap());
    let last = read_png(store.render_sprite_png("walk", 111).unwrap());
    assert_eq!(first.get_pixel(0, 0).0, [0, 0, 0, 255]);
    assert_eq!(last.get_pixel(1, 0).0, [255, 0, 0, 255]);
    assert_eq!(last.get_pixel(0, 0).0, [0; 4]);
    store.unload_graphic_list();
    assert_eq!(store.sprite_size("still"), Some((1, 1)));
    store.unload_contents();
    assert_eq!(store.sprite_size("still"), None);
}

#[test]
fn bmp_upscale_uses_half_pixel_bicubic_and_signed_rectangles() {
    let dir = TestDir::new();
    let path = dir.0.join("source.bmp");
    RgbaImage::from_fn(2, 1, |x, _| Rgba([x as u8 * 255, x as u8 * 255, x as u8 * 255, 255]))
        .save(&path).unwrap();
    let mut source = GraphicsImage::new(1);
    source.g_create_from_image(load_image_from_path(&path).unwrap());
    let mut target = GraphicsImage::new(2);
    target.g_create(4, 1).unwrap();
    let values = |image: &GraphicsImage| (0..4).map(|x| image.g_get_color(x, 0) as u8).collect::<Vec<_>>();
    target.g_draw_g(&source, Rect::new(0, 0, 4, 1), Rect::new(0, 0, 2, 1), None);
    assert_eq!(values(&target), [0, 52, 203, 255]);
    target.g_draw_g(&source, Rect::new(4, 0, -4, 1), Rect::new(0, 0, 2, 1), None);
    assert_eq!(values(&target), [255, 203, 52, 0]);
    target.g_draw_g(&source, Rect::new(4, 0, -4, 1), Rect::new(2, 0, -2, 1), None);
    assert_eq!(values(&target), [0, 52, 203, 255]);
}

#[test]
fn color_matrix_is_row_vector_then_source_over() {
    let mut source = GraphicsImage::new(1);
    source.g_create(1, 1).unwrap();
    source.g_clear(0xffff0000);
    let mut target = GraphicsImage::new(2);
    target.g_create(1, 1).unwrap();
    target.g_clear(0xff0000ff);
    let matrix = [
        [0., 1., 0., 0., 0.],
        [0., 0., 0., 0., 0.],
        [0., 0., 0., 0., 0.],
        [0., 0., 0., 0.5, 0.],
        [0.5, 0., 0., 0., 1.],
    ];
    let rect = Rect::new(0, 0, 1, 1);
    target.g_draw_g(&source, rect, rect, Some(&matrix));
    assert_eq!(target.g_get_color(0, 0), 0xff408080);
}

#[test]
fn mask_uses_blue_and_blends_all_channels_with_aliasing() {
    let mut store = ContentStore::default();
    for id in 0..3 {
        store.graphics_mut(id).g_create(3, 1).unwrap();
    }
    store.graphics_mut(0).g_clear(0x10203040);
    store.graphics_mut(1).g_clear(0x90a0b0c0);
    store.graphics_mut(2).g_set_color(0x00ff0000, 0, 0);
    store.graphics_mut(2).g_set_color(0x0000007f, 1, 0);
    store.graphics_mut(2).g_set_color(0x000000ff, 2, 0);
    store.draw_graphics_with_mask(0, 1, 2, 0, 0);
    let dest = store.graphics(0).unwrap();
    assert_eq!(dest.g_get_color(0, 0), 0x10203040);
    assert_eq!(dest.g_get_color(1, 0), 0x50607080);
    assert_eq!(dest.g_get_color(2, 0), 0x90a0b0c0);
    store.graphics_mut(2).g_clear(0xff0000ff);
    store.draw_graphics_with_mask(0, 0, 2, 1, 0);
    assert_eq!(store.graphics(0).unwrap().g_get_color(2, 0), 0x50607080);
}

#[test]
fn graphics_epoch_invalidates_sprites_and_anime_frames() {
    let mut store = ContentStore::default();
    store.graphics_mut(1).g_create(1, 1).unwrap();
    let rect = Rect::new(0, 0, 1, 1);
    let g = SpriteG::new(store.graphics(1).unwrap(), rect);
    let mut anime = SpriteAnime::new(1, 1);
    anime.add_frame(SpriteSource::Graphics { id: 1, epoch: g.graphics_epoch }, rect, (0, 0), 0);
    store.insert_sprite("kept", Sprite::SpriteG(g));
    store.insert_sprite("anime", Sprite::SpriteAnime(anime));

    // H1 parity: GDISPOSE + GCREATE on the same slot revives SpriteG & anime frames.
    store.graphics_mut(1).g_dispose();
    assert_eq!(store.sprite_size("kept"), None);
    store.graphics_mut(1).g_create(1, 1).unwrap();
    store.graphics_mut(1).g_clear(0xffffffff);
    assert_eq!(store.sprite_size("kept"), Some((1, 1)));
    assert_eq!(read_png(store.render_sprite_png("anime", 0).unwrap()).get_pixel(0, 0).0, [255; 4]);

    // Only unload_graphic_list bumps epoch and permanently detaches old graphics references.
    store.unload_graphic_list();
    store.graphics_mut(1).g_create(1, 1).unwrap();
    store.graphics_mut(1).g_clear(0xffffffff);
    assert_eq!(store.sprite_size("kept"), None);
    assert_eq!(read_png(store.render_sprite_png("anime", 1).unwrap()).get_pixel(0, 0).0, [0; 4]);
    store.unload_contents();
    assert!(store.sprite("anime").is_none());
    assert!(store.graphics(1).is_none());
}

#[test]
fn png_round_trip_preserves_transparent_rgb() {
    let dir = TestDir::new();
    let path = dir.0.join("saved.dat");
    let mut image = GraphicsImage::new(1);
    image.g_create(2, 1).unwrap();
    image.g_clear(0x00123456);
    image.g_set_color(0x88776655, 1, 0);
    image.g_save_png(&path).unwrap();
    let mut loaded = GraphicsImage::new(2);
    loaded.g_create_from_image(load_image_from_path(path).unwrap());
    assert_eq!(loaded.bitmap(), image.bitmap());
}

#[test]
fn cbg_layers_and_bottom_anchored_hit_test() {
    let mut store = ContentStore::default();
    let map = store.graphics_mut(1);
    map.g_create(1, 2).unwrap();
    map.g_set_color(0xff123456, 0, 0);
    map.g_set_color(0xfe654321, 0, 1);
    let mut cbg = CbgState::default();
    assert!(cbg.set_graphics(1, 0, 0, 0).is_err());
    cbg.set_graphics(1, 0, 0, 5).unwrap();
    cbg.set_sprite("missing", 0, 0, 5).unwrap();
    cbg.set_button_sprite(7, None, None, 0, 0, -1, Some("button")).unwrap();
    assert!(cbg.set_button_map(1));
    assert!(!cbg.set_button_map(1));
    assert_eq!(cbg.entries().iter().map(|entry| entry.zdepth).collect::<Vec<_>>(), [5, 5, 0, -1]);
    assert_eq!(cbg.hit_test(0, 8, 10, &store), Some(0x123456));
    assert_eq!(cbg.hit_test(0, 9, 10, &store), None);
    assert_eq!(cbg.hit_test(0, 7, 10, &store), None);
    assert_eq!(cbg.hit_test(-1, 8, 10, &store), None);
    assert_eq!(cbg.snapshot(&store, 0).images[0].0, store.render_graphics_png(1));
    cbg.clear_range(0, 5);
    assert_eq!(cbg.entries().len(), 2);
    cbg.clear_button();
    assert_eq!(cbg.entries().len(), 1);
    assert_eq!(cbg.hit_test(0, 8, 10, &store), None);
}

#[test]
fn graphics_sprite_uses_absolute_base_size_and_scales_its_offset() {
    let mut store = ContentStore::default();
    let source = store.graphics_mut(1);
    source.g_create(2, 1).unwrap();
    source.g_set_color(0xffff0000, 0, 0);
    source.g_set_color(0xff0000ff, 1, 0);
    let mut sprite = SpriteG::new(source, Rect::new(2, 0, -2, 1));
    sprite.dest_base_pos = (-1, 0);
    store.insert_sprite("flip", Sprite::SpriteG(sprite));
    assert_eq!(store.sprite_size("flip"), Some((2, 1)));
    store.graphics_mut(2).g_create(6, 1).unwrap();
    store.draw_sprite(2, "flip", Rect::new(0, 0, 4, 1), None, 0);
    let target = store.graphics(2).unwrap();
    assert_eq!(target.g_get_color(1, 0), 0);
    assert_eq!(target.g_get_color(2, 0), 0xff0000ff);
    assert_eq!(target.g_get_color(5, 0), 0xffff0000);
}

#[test]
fn scaled_alpha_draw_avoids_transparent_dark_fringes() {
    let mut src = GraphicsImage::new(1);
    src.g_create(2, 1).unwrap();
    src.g_set_color(0xffff_ffff, 0, 0);
    src.g_set_color(0x0000_0000, 1, 0);
    let mut dst = GraphicsImage::new(2);
    dst.g_create(4, 1).unwrap();
    dst.g_clear(0xffff_ffff);
    dst.g_draw_g(&src, Rect::new(0, 0, 4, 1), Rect::new(0, 0, 2, 1), None);
    for x in 0..4 {
        let px = dst.g_get_color(x, 0);
        assert_eq!(px & 0x00ff_ffff, 0x00ff_ffff, "dark fringe at x={x}: {px:#010x}");
    }
}

#[test]
fn render_graphics_png_encodes_only_created_slots() {
    let mut store = ContentStore::default();
    assert!(store.render_graphics_png(7).is_none());
    let graphics = store.graphics_mut(7);
    graphics.g_create(2, 1).unwrap();
    graphics.g_clear(0xff123456);
    let png = store.render_graphics_png(7).unwrap();
    let bitmap = image::load_from_memory_with_format(&png, ImageFormat::Png)
        .unwrap()
        .to_rgba8();
    assert_eq!(bitmap.dimensions(), (2, 1));
    assert_eq!(bitmap.get_pixel(1, 0).0, [0x12, 0x34, 0x56, 0xff]);
    store.graphics_mut(7).g_dispose();
    assert!(store.render_graphics_png(7).is_none());
}

#[test]
fn resource_images_decode_lazily_and_evict_lru_under_budget() {
    let dir = TestDir::new();
    let root = dir.0.join("resources");
    fs::create_dir_all(&root).unwrap();
    // Each 10x10 RGBA8 image takes 400 bytes in cache.
    RgbaImage::from_fn(10, 10, |_, _| Rgba([10, 20, 30, 255]))
        .save(root.join("a.png")).unwrap();
    RgbaImage::from_fn(10, 10, |_, _| Rgba([40, 50, 60, 255]))
        .save(root.join("b.png")).unwrap();
    RgbaImage::from_fn(10, 10, |_, _| Rgba([70, 80, 90, 255]))
        .save(root.join("c.png")).unwrap();
    fs::write(root.join("sprites.CSV"), "sa,a.png,0,0,10,10\nsb,b.png,0,0,10,10\nsc,c.png,0,0,10,10\n").unwrap();

    let mut store = ContentStore::default();
    let mut diag = DiagnosticSink::default();
    store.load_contents(&dir.0, &Config::default(), &mut diag).unwrap();
    assert!(diag.warnings().is_empty(), "{:?}", diag.warnings());
    // Startup probing must not populate decoded pixel cache.
    assert_eq!(store.image_cache_stats(), (0, 0));
    assert_eq!(store.sprite_size("sa"), Some((10, 10)));

    // Cap cache to 2 bitmaps (800 bytes).
    store.set_image_cache_budget(800);
    assert_eq!(store.sprite_get_color("sa", 0, 0).unwrap(), 0xff0a141e);
    assert_eq!(store.image_cache_stats(), (1, 400));
    assert_eq!(store.sprite_get_color("sb", 0, 0).unwrap(), 0xff28323c);
    assert_eq!(store.image_cache_stats(), (2, 800));
    // Touching "sa" keeps it hot so "sb" is evicted when "sc" loads.
    assert_eq!(store.sprite_get_color("sa", 0, 0).unwrap(), 0xff0a141e);
    assert_eq!(store.sprite_get_color("sc", 0, 0).unwrap(), 0xff46505a);
    assert_eq!(store.image_cache_stats(), (2, 800));
    // Evicted "sb" seamlessly re-decodes on demand.
    assert_eq!(store.sprite_get_color("sb", 0, 0).unwrap(), 0xff28323c);
    assert_eq!(store.image_cache_stats(), (2, 800));

    store.unload_contents();
    assert_eq!(store.image_cache_stats(), (0, 0));
}

#[test]
fn load_image_from_memory_decodes_png_and_rejects_invalid_bytes() {
    let mut store = ContentStore::default();
    let graphics = store.graphics_mut(1);
    graphics.g_create(3, 2).unwrap();
    graphics.g_set_color(0xff112233, 2, 1);
    let png = store.render_graphics_png(1).unwrap();

    let decoded = load_image_from_memory(&png).unwrap();
    assert_eq!(decoded.dimensions(), (3, 2));
    assert_eq!(decoded.get_pixel(2, 1).0, [0x11, 0x22, 0x33, 0xff]);
    assert!(load_image_from_memory(b"not-an-image").is_err());
}

fn outline_test_font() -> Option<std::sync::Arc<ab_glyph::FontVec>> {
    FontStore::new(None).resolve("")
}

#[test]
fn draw_text_outlined_none_or_zero_width_matches_plain_draw_text() {
    let Some(font) = outline_test_font() else { return };
    let mut plain = RgbaImage::new(48, 32);
    draw_text(&mut plain, &font, "A", 8, 4, 20.0, 0, 0xffff_ffff);
    for outline in [None, Some((0xffff_0000, 0)), Some((0xffff_0000, -3))] {
        let mut img = RgbaImage::new(48, 32);
        draw_text_outlined(&mut img, &font, "A", 8, 4, 20.0, 0, 0xffff_ffff, outline);
        assert_eq!(img.as_raw(), plain.as_raw());
    }
}

#[test]
fn draw_text_outlined_strokes_pen_colour_around_fill_deterministically() {
    let Some(font) = outline_test_font() else { return };
    let render = || {
        let mut img = RgbaImage::new(64, 40);
        draw_text_outlined(&mut img, &font, "A", 12, 8, 24.0, 0, 0xffff_ffff, Some((0xffff_0000, 4)));
        img
    };
    let (a, b) = (render(), render());
    assert_eq!(a.as_raw(), b.as_raw());
    let mut plain = RgbaImage::new(64, 40);
    draw_text(&mut plain, &font, "A", 12, 8, 24.0, 0, 0xffff_ffff);
    // Pixels the plain text never touched but the stroke did are pure pen red.
    let ring: Vec<_> = a.enumerate_pixels().filter(|(x, y, p)| plain.get_pixel(*x, *y)[3] == 0 && p[3] > 0).collect();
    assert!(!ring.is_empty(), "outline should add pixels outside the glyph");
    assert!(ring.iter().all(|(_, _, p)| p[0] > 0 && p[1] == 0 && p[2] == 0));
    // Fully covered fill pixels stay white (fill drawn on top of the stroke).
    let solid = plain.enumerate_pixels().find(|(_, _, p)| p[3] == 255).expect("a solid glyph pixel");
    assert_eq!(a.get_pixel(solid.0, solid.1).0, [255, 255, 255, 255]);
}

#[test]
fn whole_file_assets_match_rendered_pixels_and_crops_use_png() {
    let dir = TestDir::new();
    let root = dir.0.join("resources");
    fs::create_dir(&root).unwrap();
    let pixels = RgbaImage::from_fn(3, 1, |x, _| match x {
        0 => Rgba([0; 4]), 1 => Rgba([19, 92, 13, 71]), _ => Rgba([7, 8, 9, 255]),
    });
    for (ext, mime) in [("png", "image/png"), ("webp", "image/webp")] {
        let file = root.join(format!("sheet.{ext}"));
        pixels.save(&file).unwrap();
        fs::write(root.join("sheet.csv"), format!("full,sheet.{ext}\ncrop,sheet.{ext},1,0,1,1")).unwrap();
        let mut store = ContentStore::default();
        store.load_contents(&dir.0, &Config::default(), &mut DiagnosticSink::default()).unwrap();
        let asset = store.render_sprite_asset("full", 0).unwrap();
        assert_eq!(asset, (fs::read(file).unwrap(), mime, true));
        assert_eq!(image::load_from_memory(&asset.0).unwrap().to_rgba8(), read_png(store.sprite_png("FULL", 0).unwrap()));
        assert_eq!(asset, store.render_sprite_asset("Full", 22).unwrap());
        let crop = store.render_sprite_asset("crop", 0).unwrap();
        assert_eq!(crop.1, "image/png");
        assert_eq!(read_png(crop.0).dimensions(), (1, 1));
    }
}

#[test]
fn resource_image_paths_stay_inside_resources_and_keep_declared_rects() {
    let dir = TestDir::new();
    let sub = dir.0.join("resources").join("sub");
    fs::create_dir_all(&sub).unwrap();
    RgbaImage::new(2, 2).save(dir.0.join("resources").join("Shared.png")).unwrap();
    RgbaImage::new(2, 2).save(dir.0.join("outside.png")).unwrap();
    let absolute = dir.0.join("outside.png");
    fs::write(sub.join("sprites.csv"), format!(concat!(
        "up,..\\shared.png\n",
        "wide, ../Shared.png ,1,0,5,2\n",
        "escape,../../outside.png\n",
        "sneaky,../sub/../../outside.png\n",
        "absolute,{}\n",
    ), absolute.display())).unwrap();
    let mut store = ContentStore::default();
    let mut diag = DiagnosticSink::default();
    store.load_contents(&dir.0, &Config::default(), &mut diag).unwrap();
    // `..` that stays under resources/ works; a partly outside rectangle is not clipped (C#).
    assert_eq!(store.sprite_size("up"), Some((2, 2)));
    assert_eq!(store.sprite_size("wide"), Some((5, 2)));
    for name in ["escape", "sneaky", "absolute"] {
        assert_eq!(store.sprite_size(name), None, "{name}");
    }
    assert_eq!(diag.warnings().len(), 3, "{:?}", diag.warnings());
}

#[test]
fn oversized_sprites_are_not_rendered() {
    let mut store = ContentStore::default();
    store.insert_sprite("huge", Sprite::SpriteAnime(SpriteAnime::new(i32::MAX, i32::MAX)));
    assert_eq!(store.render_sprite_png("huge", 0), None);
}

#[cfg(unix)]
fn try_symlink_file(src: &std::path::Path, dst: &std::path::Path) -> bool { std::os::unix::fs::symlink(src, dst).is_ok() }
#[cfg(windows)]
fn try_symlink_file(src: &std::path::Path, dst: &std::path::Path) -> bool { std::os::windows::fs::symlink_file(src, dst).is_ok() }

#[test]
fn registered_image_swapped_for_symlink_after_load_is_not_followed() {
    let dir = TestDir::new();
    let root = dir.0.join("resources");
    fs::create_dir(&root).unwrap();
    let pixels = RgbaImage::from_fn(2, 1, |x, _| Rgba([x as u8 * 255, 0, 0, 255]));
    pixels.save(root.join("sheet.png")).unwrap();
    let outside = dir.0.join("outside.png");
    RgbaImage::from_pixel(2, 1, Rgba([1, 2, 3, 255])).save(&outside).unwrap();
    fs::write(root.join("sheet.csv"), "full,sheet.png
crop,sheet.png,1,0,1,1
").unwrap();
    let mut store = ContentStore::default();
    store.load_contents(&dir.0, &Config::default(), &mut DiagnosticSink::default()).unwrap();
    assert_eq!(store.sprite_size("full"), Some((2, 1)));
    // Nothing decoded or encoded yet: the swap below happens before the first lazy load.
    fs::remove_file(root.join("sheet.png")).unwrap();
    if !try_symlink_file(&outside, &root.join("sheet.png")) {
        eprintln!("skipping symlink assertions: OS denied symlink creation");
        return;
    }
    assert_eq!(store.render_sprite_png("full", 0), None);
    assert_eq!(store.render_sprite_png("crop", 0), None);
    assert_eq!(store.render_sprite_asset("full", 0), None);
    assert_eq!(store.render_sprite_asset("crop", 0), None);
}

#[test]
fn verify_path_without_canonical_root_rejects_symlinks_and_parent_dirs() {
    use crate::resources::ResourceRoot;
    let dir = TestDir::new();
    let root_dir = dir.0.join("resources");
    fs::create_dir_all(root_dir.join("sub")).unwrap();
    fs::write(root_dir.join("sub").join("ok.png"), b"x").unwrap();
    let outside = dir.0.join("outside.png");
    fs::write(&outside, b"x").unwrap();
    for canonical in [None, Some(fs::canonicalize(&root_dir).unwrap())] {
        let root = ResourceRoot { dir: root_dir.clone(), canonical: canonical.clone() };
        let ok = root.verify_path(&root_dir.join("sub").join("ok.png"));
        assert!(ok.is_some(), "{canonical:?}");
        if canonical.is_none() {
            assert_eq!(ok.unwrap(), root_dir.join("sub").join("ok.png"));
        }
        // `..` components, paths outside the root, the root itself and directories are refused.
        assert_eq!(root.verify_path(&root_dir.join("sub").join("..").join("sub").join("ok.png")), None);
        assert_eq!(root.verify_path(&root_dir.join("..").join("outside.png")), None);
        assert_eq!(root.verify_path(&outside), None);
        assert_eq!(root.verify_path(&root_dir), None);
        assert_eq!(root.verify_path(&root_dir.join("sub")), None);
        assert_eq!(root.verify_path(&root_dir.join("sub").join("missing.png")), None);
    }
    if !try_symlink_file(&outside, &root_dir.join("sub").join("link.png"))
        || !try_symlink_file(&root_dir.join("sub").join("ok.png"), &root_dir.join("inner_link.png"))
    {
        eprintln!("skipping symlink assertions: OS denied symlink creation");
        return;
    }
    let root = ResourceRoot { dir: root_dir.clone(), canonical: None };
    assert_eq!(root.verify_path(&root_dir.join("sub").join("link.png")), None);
    assert_eq!(root.verify_path(&root_dir.join("inner_link.png")), None);
}

/// Directory links: a real symlink where allowed, else (Windows without the symlink privilege)
/// an NTFS junction, which needs no privilege.
fn try_link_dir(src: &std::path::Path, dst: &std::path::Path) -> bool {
    #[cfg(unix)]
    { std::os::unix::fs::symlink(src, dst).is_ok() }
    #[cfg(windows)]
    {
        let win = |p: &std::path::Path| p.to_string_lossy().replace('/', "\\");
        std::os::windows::fs::symlink_dir(src, dst).is_ok()
            || std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(win(dst)).arg(win(src))
                .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                .status().is_ok_and(|s| s.success())
    }
}

#[test]
fn verify_path_rejects_linked_intermediate_directories() {
    use crate::resources::ResourceRoot;
    let dir = TestDir::new();
    let root_dir = dir.0.join("resources");
    fs::create_dir_all(root_dir.join("real")).unwrap();
    fs::write(root_dir.join("real").join("a.png"), b"x").unwrap();
    let outside = dir.0.join("outside_dir");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("a.png"), b"x").unwrap();
    if !try_link_dir(&outside, &root_dir.join("out_link")) || !try_link_dir(&root_dir.join("real"), &root_dir.join("in_link")) {
        eprintln!("skipping directory link assertions: OS denied link creation");
        return;
    }
    // Rust's std reports name-surrogate reparse points (symlinks and NTFS junctions) as symlinks,
    // and those stay unconditionally refused. Non-surrogate reparse points such as OneDrive's
    // IO_REPARSE_TAG_CLOUD are not, and are allowed only when the canonical root check applies.
    let in_link_is_symlink = fs::symlink_metadata(root_dir.join("in_link")).unwrap().file_type().is_symlink();
    for canonical in [None, Some(fs::canonicalize(&root_dir).unwrap())] {
        let has_canonical = canonical.is_some();
        let root = ResourceRoot { dir: root_dir.clone(), canonical };
        assert!(root.verify_path(&root_dir.join("real").join("a.png")).is_some());
        // A link leading outside `resources/` is always refused.
        assert_eq!(root.verify_path(&root_dir.join("out_link").join("a.png")), None, "canonical={has_canonical}");
        let inner = root.verify_path(&root_dir.join("in_link").join("a.png"));
        if has_canonical && !in_link_is_symlink {
            // A non-symlink reparse point whose canonical target stays inside `resources/` is
            // allowed (OneDrive cloud-reparse compatibility).
            assert!(inner.is_some_and(|p| p.starts_with(fs::canonicalize(&root_dir).unwrap())));
        } else {
            assert_eq!(inner, None, "canonical={has_canonical} symlink={in_link_is_symlink}");
        }
    }
}

#[test]
fn image_dir_swapped_for_link_after_load_is_not_followed() {
    let dir = TestDir::new();
    let root = dir.0.join("resources");
    fs::create_dir_all(root.join("img")).unwrap();
    RgbaImage::from_pixel(2, 1, Rgba([9, 9, 9, 255])).save(root.join("img").join("sheet.png")).unwrap();
    let outside = dir.0.join("outside_dir");
    fs::create_dir_all(&outside).unwrap();
    RgbaImage::from_pixel(2, 1, Rgba([1, 2, 3, 255])).save(outside.join("sheet.png")).unwrap();
    fs::write(root.join("sheet.csv"), "full,img/sheet.png
").unwrap();
    let mut store = ContentStore::default();
    store.load_contents(&dir.0, &Config::default(), &mut DiagnosticSink::default()).unwrap();
    assert_eq!(store.sprite_size("full"), Some((2, 1)));
    fs::remove_dir_all(root.join("img")).unwrap();
    if !try_link_dir(&outside, &root.join("img")) {
        eprintln!("skipping directory link assertions: OS denied link creation");
        return;
    }
    assert_eq!(store.render_sprite_png("full", 0), None);
    assert_eq!(store.render_sprite_asset("full", 0), None);
}

/// A 512x512 picture (1 MiB) whose top half differs per `seed` and whose bottom half is shared.
fn composed(store: &mut ContentStore, id: i32, seed: u32) {
    let image = RgbaImage::from_fn(512, 512, |x, y| {
        if y < 256 { Rgba([seed as u8, x as u8, y as u8, 255]) } else { Rgba([x as u8, 0, 9, (x ^ y) as u8]) }
    });
    store.graphics_mut(id).g_create_from_image(image);
}

#[test]
fn idle_graphics_are_tiled_and_read_back_unchanged() {
    let mut store = ContentStore::default();
    for id in 0..20 {
        composed(&mut store, id, id as u32);
    }
    store.insert_sprite("FACE", Sprite::SpriteG(SpriteG::new(store.graphics(7).unwrap(), Rect::new(0, 0, 512, 512))));
    store.compact_idle_graphics();
    let (decoded, _, _) = store.graphics_memory();
    assert_eq!(decoded, 0, "20 MiB of pictures is over the idle budget");
    assert!(store.sprite("FACE").unwrap().is_created(&store));
    assert_eq!(store.graphics(3).unwrap().size(), Some((512, 512)));
    assert_eq!(store.graphics_memory().0, 0, "existence and size checks do not decode");
    assert_eq!(store.graphics(3).unwrap().g_get_color(5, 300), 0x0005_0009 | (u32::from(5u8 ^ 44) << 24));
    assert_eq!(store.graphics(19).unwrap().g_get_color(1, 2), 0xff13_0102);
    let png = read_png(store.render_sprite_png("FACE", 0).unwrap());
    assert_eq!(png.get_pixel(4, 3), &Rgba([7, 4, 3, 255]));
    // Drawing into a tiled picture decodes it; the next idle pass tiles the new pixels.
    store.graphics_mut(4).g_set_color(0xff01_0203, 0, 0);
    for id in 0..20 {
        let _ = store.graphics(id).unwrap().bitmap();
    }
    store.compact_idle_graphics();
    assert_eq!(store.graphics_memory().0, 0);
    assert_eq!(store.graphics(4).unwrap().g_get_color(0, 0), 0xff01_0203);
    assert_eq!(store.graphics(4).unwrap().g_get_color(1, 0), 0xff04_0100);
}

#[test]
fn small_idle_graphics_stay_decoded() {
    let mut store = ContentStore::default();
    composed(&mut store, 0, 1);
    store.compact_idle_graphics();
    assert_eq!(store.graphics_memory().0, 512 * 512 * 4);
}

#[test]
fn composing_many_pictures_tiles_all_but_the_one_being_drawn() {
    let mut store = ContentStore::default();
    for id in 0..100 {
        composed(&mut store, id, id as u32);
        store.graphics_mut(id).g_set_color(0xff00_0000 | id as u32, 0, 0);
        // Checked every 16 writes: at most 8 more pictures than the 64 MiB budget.
        assert!(store.graphics_memory().0 <= 72 << 20, "decoded pixels stay near the budget");
    }
    assert!(store.graphics_memory().1 > 0);
    for id in 0..100 {
        let image = store.graphics(id).unwrap();
        assert_eq!(image.g_get_color(0, 0), 0xff00_0000 | id as u32);
        assert_eq!(image.g_get_color(511, 511), u32::from_be_bytes([(511u32 ^ 511) as u8, 255, 0, 9]));
    }
}

#[test]
fn g_get_color_and_sprite_get_color_on_tiled_graphics_do_not_decode() {
    let mut store = ContentStore::default();
    for id in 0..20 {
        composed(&mut store, id, id as u32);
    }
    let sprite = SpriteG::new(store.graphics(7).unwrap(), Rect::new(2, 1, 10, 10));
    store.insert_sprite("S_TILE", Sprite::SpriteG(sprite));
    store.compact_idle_graphics();
    assert_eq!(store.graphics_memory().0, 0);

    for id in 0..20 {
        assert_eq!(
            store.graphics(id).unwrap().g_get_color(4, 3),
            u32::from_be_bytes([255, id as u8, 4, 3]),
        );
    }
    assert_eq!(
        store.sprite_get_color("S_TILE", 2, 2).unwrap(),
        u32::from_be_bytes([255, 7, 4, 3]),
    );
    assert_eq!(store.graphics_memory().0, 0, "pixel queries must leave tiled canvases compacted");
}

#[test]
fn dispose_graphics_prunes_orphaned_tiles_on_idle_below_budget_and_preserves_epoch() {
    let mut store = ContentStore::default();
    for id in 0..20 {
        composed(&mut store, id, id as u32);
    }
    let sprite = SpriteG::new(store.graphics(1).unwrap(), Rect::new(0, 0, 512, 512));
    store.insert_sprite("REVIVE", Sprite::SpriteG(sprite));
    store.compact_idle_graphics();
    assert!(store.graphics_memory().1 > 0);

    // Keep slot 0 alive with an active canvas, dispose 1..20 so idle decoded stays below 16 MiB.
    for id in 1..20 {
        assert!(store.dispose_graphics(id));
    }
    assert!(!store.dispose_graphics(1));
    assert_eq!(store.sprite_size("REVIVE"), None);
    let tiles_before_idle = store.graphics_memory().1;
    store.graphics_mut(20).g_create(64, 64).unwrap();
    store.compact_idle_graphics();
    let tiles_after_idle = store.graphics_memory().1;
    assert!(tiles_after_idle < tiles_before_idle, "orphaned tiles from disposed slots should prune below budget");

    // Re-creating disposed slot 1 before unload_graphic_list revives SpriteG with same epoch.
    store.graphics_mut(1).g_create(512, 512).unwrap();
    assert_eq!(store.sprite_size("REVIVE"), Some((512, 512)));

    // Disposing all monotonic IDs shrinks tiles back to zero.
    for id in [0, 1, 20] {
        assert!(store.dispose_graphics(id));
    }
    assert_eq!(store.graphics_memory().1, 0);
}
