use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use emuera_console::{CbgViewSnapshot, SpriteLookup};
use emuera_content::{GraphicsImage, Sprite};
use emuera_core::{Config, EmueraError, PositionRef, ReplaceConfig, TextDrawingMode, WarningLevel};
use emuera_runtime::{ButtonValue, ConsoleStyleState, DisplayPart, FrontendEvent, HeadlessConsole, InputRequest, InputResponse, Process, RunOutcome, RuntimeConsole, RuntimeGame};
use emuera_script::ConsoleQuery;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "emuera-content-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("create {}: {error}", path.display()),
            }
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove content test directory");
    }
}

#[derive(Default)]
struct Capture {
    inner: HeadlessConsole,
    events: Rc<RefCell<Vec<FrontendEvent>>>,
}

impl Capture {
    fn collect(&mut self) {
        self.events.borrow_mut().extend(self.inner.take_frontend_events());
    }
}

impl ConsoleQuery for Capture {
    fn set_anime_timer(&mut self, ms: i32) {
        self.inner.set_anime_timer(ms);
        self.collect();
    }

    fn emit_system_line(&mut self, line: &str) -> bool {
        let handled = self.inner.emit_system_line(line);
        self.collect();
        handled
    }

    fn emit_print_html_with_lookup(
        &mut self,
        html: &str,
        no_newline: bool,
        lookup: Option<&emuera_script::SpriteSizeLookup<'_>>,
    ) -> Result<(), EmueraError> {
        let res = self.inner.emit_print_html_with_lookup(html, no_newline, lookup);
        self.collect();
        res
    }

    fn emit_print_img_with_lookup(
        &mut self,
        name: &str,
        lookup: Option<&emuera_script::SpriteSizeLookup<'_>>,
    ) {
        self.inner.emit_print_img_with_lookup(name, lookup);
        self.collect();
    }
}

macro_rules! forward_console {
    ($(fn $name:ident($($arg:ident: $ty:ty),*) $(-> $result:ty)?;)*) => {
        $(fn $name(&mut self, $($arg: $ty),*) $(-> $result)? {
            self.inner.$name($($arg),*)
        })*
    };
}

impl RuntimeConsole for Capture {
    forward_console! {
        fn print(text: &str);
        fn print_plain(text: &str);
        fn print_single_line(text: &str);
        fn print_html(html: &str, no_newline: bool) -> Result<(), EmueraError>;
        fn print_img(name: &str);
        fn print_shape(kind: &str, params: &[i32]);
        fn print_temporary_line(text: &str);
        fn print_c(text: &str, right_align: bool, config: &Config);
        fn draw_line(config: &Config);
        fn draw_custom_line(pattern: &str, config: &Config) -> Result<(), EmueraError>;
        fn set_draw_line_str(s: Option<String>);
        fn print_button(text: &str, value: ButtonValue);
        fn clear_lines(count: usize);
        fn clear_text_box();
        fn debug_print(text: &str);
        fn debug_new_line();
        fn debug_clear();
        fn reset_style();
        fn set_use_user_style(v: bool);
        fn set_use_set_color_style(v: bool);
        fn set_is_timeout(v: bool);
        fn set_is_skip(v: bool);
        fn set_tooltip_color(fg: i64, bg: i64);
        fn set_tooltip_delay(ms: i32);
        fn set_tooltip_duration(ms: i32);
        fn set_position(position: Option<PositionRef<'_>>, function: &str);
        fn configure(config: &Config, replace: &ReplaceConfig);
    }

    fn as_query_mut(&mut self) -> &mut dyn ConsoleQuery { self }
    fn style(&self) -> &ConsoleStyleState { self.inner.style() }
    fn style_mut(&mut self) -> &mut ConsoleStyleState { self.inner.style_mut() }
    fn output_log(&self, path: &Path, hide_info: bool, config: &Config) -> Result<bool, EmueraError> {
        self.inner.output_log(path, hide_info, config)
    }

    fn new_line(&mut self) {
        self.inner.new_line();
        self.collect();
    }

    fn print_html_with_sprites(&mut self, html: &str, no_newline: bool, sprites: Option<&dyn SpriteLookup>) -> Result<(), EmueraError> {
        self.inner.print_html_with_sprites(html, no_newline, sprites)?;
        self.collect();
        Ok(())
    }

    fn print_img_with_sprites(&mut self, name: &str, sprites: Option<&dyn SpriteLookup>) {
        self.inner.print_img_with_sprites(name, sprites);
        self.collect();
    }

    fn clear_display(&mut self) {
        self.inner.clear_display();
        self.collect();
    }

    fn on_wait_input(&mut self, req: &InputRequest) {
        self.inner.on_wait_input(req);
        self.collect();
    }

    fn emit_cbg_changed(&mut self, snapshot: CbgViewSnapshot) {
        self.inner.emit_cbg_changed(snapshot);
        self.collect();
    }

    fn emit_set_anime_timer(&mut self, ms: i32) {
        self.inner.emit_set_anime_timer(ms);
        self.collect();
    }
}

struct Fixture {
    process: Process,
    events: Rc<RefCell<Vec<FrontendEvent>>>,
    root: TempDir,
    saves: TempDir,
}

impl Fixture {
    fn new(body: &str) -> Self {
        Self::configure(body, |_| {})
    }

    fn configure(body: &str, configure: impl FnOnce(&mut Config)) -> Self {
        let root = TempDir::new();
        let saves = TempDir::new();
        for dir in ["csv", "erb", "resources"] {
            fs::create_dir(root.0.join(dir)).unwrap();
        }
        fs::write(root.0.join("csv/GAMEBASE.CSV"), "\u{feff}コード,12345\n").unwrap();
        fs::write(root.0.join("erb/test.erb"), format!("\u{feff}@SYSTEM_TITLE\n{body}\nWAIT\n")).unwrap();
        fs::write(root.0.join("emuera.config"), "DisplayWarningLevel:0\n").unwrap();
        let resources = root.0.join("resources");
        let mut image = GraphicsImage::new(0);
        image.g_create(2, 1).unwrap();
        image.g_set_color(0xff80_2040, 0, 0);
        image.g_set_color(0xff20_8040, 1, 0);
        image.g_save_png(resources.join("pair.png")).unwrap();
        // A 24-bit BMP with one padded row, two BGR pixels, and a 54-byte header.
        #[rustfmt::skip]
        let bmp = [
            0x42, 0x4d, 62, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0,
            40, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0, 1, 0, 24, 0,
            0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0,
            64, 32, 128, 64, 128, 32, 0, 0,
        ];
        fs::write(resources.join("pair.bmp"), bmp).unwrap();
        fs::write(resources.join("sprites.csv"), concat!(
            "pair,pair.png,0,0,2,1,3,4\n",
            "pair,pair.bmp,1,0,1,1\n",
            "bmp,pair.bmp\n",
            "cycle,ANIME,1,1\n",
            "cycle,pair.png,0,0,1,1,0,0,20\n",
            "cycle,pair.bmp,1,0,1,1,0,0,30\n",
        )).unwrap();
        fs::write(resources.join("ignored.csvX"), "ignored,pair.png\n").unwrap();

        let mut game = RuntimeGame::load_from_dir(&root.0, Some(saves.0.clone()), false, false).unwrap();
        game.config.text_drawing_mode = TextDrawingMode::Graphics;
        configure(&mut game.config);
        let console = Capture::default();
        let events = Rc::clone(&console.events);
        let mut process = Process::new(game, Box::new(console));
        process.begin_title().unwrap();
        Self { process, events, root, saves }
    }

    fn run(&mut self) -> Result<RunOutcome, EmueraError> {
        let warnings = self.process.game().diag.warnings();
        assert!(!warnings.iter().any(|warning| warning.level >= WarningLevel::Error), "{warnings:#?}");
        self.process.run(10_000)
    }

    fn wait(&mut self) {
        assert!(matches!(self.run().unwrap(), RunOutcome::WaitInput(_)));
    }

    fn resume(&mut self) {
        self.process.submit_input(InputResponse::Enter).unwrap();
        self.wait();
    }

    fn error(&mut self, expected: &str) {
        let error = self.run().unwrap_err().to_string();
        assert!(error.contains(expected), "{error}");
    }

    fn pixels(&self, id: i32) -> Vec<u32> {
        self.process.contents().graphics(id).unwrap().bitmap().unwrap().pixels()
            .map(|pixel| u32::from_be_bytes([pixel[3], pixel[0], pixel[1], pixel[2]]))
            .collect()
    }
}

const LEFT: u32 = 0xff80_2040;
const RIGHT: u32 = 0xff20_8040;

#[test]
fn resource_csv_png_bmp_duplicates_and_animation() {
    let mut fixture = Fixture::new(r#"
SIF SPRITECREATED("ignored") != 0 || SPRITECREATED("pair") != 1
    THROW resource discovery
SIF SPRITEWIDTH("pair") != 2 || SPRITEHEIGHT("pair") != 1
    THROW first definition dimensions
SIF SPRITEPOSX("pair") != 3 || SPRITEPOSY("pair") != 4
    THROW CSV position
SIF SPRITEGETCOLOR("pair",0,0) != 0xFF802040 || SPRITEGETCOLOR("bmp",1,0) != 0xFF208040
    THROW file sprite pixels
SIF SPRITECREATED("cycle") != 1
    THROW CSV animation
GCREATEFROMFILE(1,"pair.bmp")
SIF SPRITEANIMECREATE("dynamic",1,1) != 1
    THROW animation creation
SIF SPRITEANIMEADDFRAME("dynamic",1,0,0,1,1,0,0,20) != 1
    THROW first frame
SIF SPRITEANIMEADDFRAME("dynamic",1,1,0,1,1,0,0,30) != 1
    THROW second frame
"#);
    fixture.wait();
    assert_eq!(fixture.process.game().diag.warnings().iter()
        .filter(|w| w.message == "Duplicate sprite: PAIR").count(), 1);
    for name in ["cycle", "dynamic"] {
        let Some(Sprite::SpriteAnime(anime)) = fixture.process.contents().sprite(name) else {
            panic!("missing animation {name}");
        };
        anime.reset_time();
        assert_eq!(anime.active_frame(0).unwrap().src_rect.x, 0);
        assert_eq!(anime.active_frame(20).unwrap().src_rect.x, 0);
        assert_eq!(anime.active_frame(21).unwrap().src_rect.x, 1);
        assert_eq!(anime.active_frame(50).unwrap().src_rect.x, 0);
    }
}

#[test]
fn canvas_creation_brush_pixels_and_disposal() {
    let mut fixture = Fixture::new(r#"
SIF GCREATED(1) != 0 || GCREATE(1,3,2) != 1
    THROW create
SIF GCREATED(1) != 1 || GWIDTH(1) != 3 || GHEIGHT(1) != 2
    THROW canvas dimensions
GCLEAR(1,0x80403020)
GFILLRECTANGLE(1,0,0,1,1)
SIF GGETCOLOR(1,0,0) != (0xFF000000 | GETDEFBGCOLOR())
    THROW default brush
GSETBRUSH(1,0xFF123456)
GFILLRECTANGLE(1,1,0,2,1)
GSETCOLOR(1,0x7FABCDEF,2,1)
SIF GGETCOLOR(1,1,0) != 0xFF123456 || GGETCOLOR(1,2,0) != 0xFF123456
    THROW explicit brush
SIF GGETCOLOR(1,2,1) != 0x7FABCDEF || GGETCOLOR(1,0,1) != 0x80403020
    THROW canvas colors
SIF GDISPOSE(1) != 1 || GCREATED(1) != 0
    THROW dispose
SIF GCREATEFROMFILE(2,"pair.png") != 1
    THROW relative file load
"#);
    fixture.wait();
    assert_eq!(fixture.pixels(2), [LEFT, RIGHT]);
}

#[test]
fn drawing_arities_bmp_scaling_color_matrices_and_self_blit() {
    let mut fixture = Fixture::new(r#"
#DIM MATRIX2,5,5
#DIM MATRIX3,2,5,5
MATRIX2:0:0 = 128
MATRIX2:1:1 = 256
MATRIX2:2:2 = 256
MATRIX2:3:3 = 256
MATRIX3:1:0:0 = 256
MATRIX3:1:1:1 = 128
MATRIX3:1:2:2 = 256
MATRIX3:1:3:3 = 256
GCREATEFROMFILE(1,"pair.bmp")
GCREATE(2,8,5)
GDRAWSPRITE(2,"bmp")
GDRAWSPRITE(2,"bmp",2,0)
GDRAWSPRITE(2,"bmp",0,1,4,2)
GDRAWSPRITE(2,"bmp",4,1,2,1,MATRIX2:0:0)
GDRAWSPRITE(2,"bmp",6,1,2,1,MATRIX3:1:0:0)
GDRAWG(2,1,2,3,-2,1,0,0,2,1)
GDRAWG(2,1,2,3,2,1,0,0,2,1,MATRIX3:1:0:0)
GDRAWG(2,2,1,4,4,1,0,0,4,1)
GDRAWG(2,2,2,4,4,1,1,4,4,1)
GDRAWG(2,1,4,2,4,1,0,0,2,1)
"#);
    fixture.wait();
    assert_eq!(fixture.pixels(1), [LEFT, RIGHT]);
    let pixels = fixture.pixels(2);
    assert_eq!(&pixels[..4], &[LEFT, RIGHT, LEFT, RIGHT]);
    // Half-pixel centers with clamped edge samples. The two rows sample the same source row.
    let scaled = [0xff87_1940, 0xff6d_3440, 0xff34_6d40, 0xff19_8740];
    assert_eq!(&pixels[8..12], &scaled);
    assert_eq!(&pixels[16..20], &scaled);
    assert_eq!(&pixels[20..24], &scaled);
    assert_eq!(&pixels[12..16], &[0xff40_2040, 0xff10_8040, 0xff80_1040, 0xff20_4040]);
    assert_eq!(&pixels[24..28], &[RIGHT, LEFT, 0xff80_1040, 0xff20_4040]);
    assert_eq!(&pixels[34..38], &[LEFT, RIGHT, LEFT, RIGHT]);
}

#[test]
fn mask_blending_uses_blue_and_blends_all_rgba_channels() {
    let mut fixture = Fixture::new(r#"
GCREATE(1,5,2)
GCREATE(2,3,1)
GCREATE(3,3,1)
GCLEAR(1,0x40506070)
GCLEAR(2,0xE0C0A080)
GSETCOLOR(3,0xFFFFFF00,0,0)
GSETCOLOR(3,0x000000FF,1,0)
GSETCOLOR(3,0x12804080,2,0)
SIF GDRAWGWITHMASK(1,2,3,1,1) != 1
    THROW mask draw
"#);
    fixture.wait();
    let mix = |src: u32, dst: u32| ((src * 129 + dst * 127) >> 8) as u8;
    let blended = u32::from_be_bytes([mix(224,64),mix(192,80),mix(160,96),mix(128,112)]);
    let dest = 0x4050_6070;
    assert_eq!(fixture.pixels(1), [dest,dest,dest,dest,dest,dest,dest,0xe0c0_a080,blended,dest]);
}

#[test]
fn dynamic_sprites_move_flip_dispose_and_validate() {
    let mut fixture = Fixture::new(r#"
GCREATEFROMFILE(1,"pair.png")
GCREATE(2,2,1)
SIF SPRITECREATE("whole",1) != 1 || SPRITECREATE("flip",1,2,0,-2,1) != 1
    THROW sprite creation
SPRITESETPOS("whole",9,8)
SPRITEMOVE("whole",-3,2)
SIF SPRITEPOSX("whole") != 6 || SPRITEPOSY("whole") != 10
    THROW sprite movement
GDRAWSPRITE(2,"flip",0,0,2,1)
SIF SPRITEDISPOSE("whole") != 1 || SPRITECREATED("whole") != 0
    THROW sprite disposal
"#);
    fixture.wait();
    assert_eq!(fixture.pixels(2), [RIGHT, LEFT]);
    Fixture::new("GCREATE(1,2,1)\nSPRITECREATE(\"outside\",1,1,0,2,1)")
        .error("Sprite rectangle outside graphics image");
    Fixture::new("SPRITEGETCOLOR(\"cycle\",0,0)").error("does not support animated sprites");
}

#[test]
fn png_round_trip_honors_save_override_and_save_folder() {
    for use_save_folder in [false, true] {
        let mut fixture = Fixture::configure(r#"
GCREATEFROMFILE(1,"pair.png")
GSETCOLOR(1,0x80402010,1,0)
SIF GSAVE(1,7) != 1 || GLOAD(2,7) != 1
    THROW PNG round trip
"#, |config| config.use_save_folder = use_save_folder);
        fixture.wait();
        let relative = if use_save_folder { "sav/img0007.png" } else { "img0007.png" };
        let bytes = fs::read(fixture.saves.0.join(relative)).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(!fixture.root.0.join(relative).exists());
        assert_eq!(fixture.pixels(1), [LEFT, 0x8040_2010]);
        assert_eq!(fixture.pixels(2), fixture.pixels(1));
    }
}

#[test]
fn cbg_snapshots_button_map_removals_and_timer() {
    let mut fixture = Fixture::new(r#"
GCREATE(1,2,1)
GSETCOLOR(1,0xFF00002A,0,0)
GSETCOLOR(1,0xFE00002B,1,0)
CBGSETG(1,4,5,-3)
CBGSETSPRITE("pair",1,2,10)
CBGSETBUTTONSPRITE(42,"pair","bmp",3,4,20)
CBGSETBUTTONSPRITE(43,"bmp","pair",5,6,15,"tip")
CBGSETBMAPG(1)
SETANIMETIMER(40)
WAIT
CBGREMOVEBMAP()
WAIT
CBGREMOVERANGE(10,15)
WAIT
CBGSETBMAPG(1)
CBGCLEARBUTTON()
WAIT
CBGCLEAR()
"#);
    fixture.wait();
    let hit = |fixture: &Fixture, x, y| fixture.process.cbg()
        .hit_test(x,y,100,fixture.process.contents());
    assert_eq!(hit(&fixture,0,99), Some(42));
    assert_eq!(hit(&fixture,1,99), None);
    assert_eq!(hit(&fixture,0,98), None);
    assert_eq!(hit(&fixture,2,99), None);
    {
        let events = fixture.events.borrow();
        let snapshot = events.iter().rev().find_map(|event| match event {
            FrontendEvent::UpdateCbg(snapshot) => Some(snapshot),
            _ => None,
        }).unwrap();
        assert!(snapshot.has_button_map);
        assert_eq!(snapshot.layers.iter().map(|layer| layer.zdepth).collect::<Vec<_>>(), [20,15,10,-3]);
        assert_eq!(snapshot.layers[0].tooltip, None);
        assert_eq!(snapshot.layers[1].tooltip.as_deref(), Some("tip"));
        assert_eq!((snapshot.layers[1].x, snapshot.layers[1].y, snapshot.layers[1].button_value), (5,6,43));
        assert!(events.contains(&FrontendEvent::SetAnimeTimer(40)));
    }
    fixture.resume();
    assert_eq!(hit(&fixture,0,99), None);
    let depths = |fixture: &Fixture| fixture.process.cbg().entries().iter()
        .map(|entry| entry.zdepth).collect::<Vec<_>>();
    fixture.resume();
    assert_eq!(depths(&fixture), [20,0,-3]);
    fixture.resume();
    assert_eq!(depths(&fixture), [0,-3]);
    assert_eq!(hit(&fixture,0,99), None);
    fixture.resume();
    assert_eq!(depths(&fixture), [0]);
    Fixture::new("CBGSETSPRITE(\"pair\",0,0,0)").error("zdepth 0 is reserved");
}

#[test]
fn console_resolves_print_img_and_html_images() {
    let mut fixture = Fixture::new(r#"
PRINT_IMG "pair"
PRINTL
HTML_PRINT "<img src='bmp' height='200' ypos='-50'>"
HTML_PRINT "<img src='missing'>"
"#);
    fixture.wait();
    let fs = fixture.process.game().config.font_size;
    let events = fixture.events.borrow();
    let images = events.iter().filter_map(|event| match event {
        FrontendEvent::PrintLines(lines) => Some(lines),
        _ => None,
    }).flatten().flat_map(|line| &line.buttons).flat_map(|button| &button.parts)
        .filter_map(|part| match part {
            DisplayPart::Image(image) => Some(image),
            _ => None,
        }).collect::<Vec<_>>();
    assert_eq!(images.len(),3);
    let plain = images[0];
    assert_eq!(plain.resource_name,"pair");
    assert!(!plain.missing);
    assert_eq!((plain.width,plain.dest_h,plain.top,plain.bottom),(2*fs,fs,0,fs));
    let html = images[1];
    assert!(!html.missing);
    assert_eq!((html.width,html.dest_h,html.top,html.bottom),(4*fs,2*fs,-fs/2,2*fs-fs/2));
    let missing = images[2];
    assert!(missing.missing);
    assert_eq!(missing.alt_text,"<img src='missing'>");
    assert!(missing.width > 0);
}

#[test]
fn winapi_restricts_graphics_and_preserves_file_sprite_queries() {
    for expression in ["GCREATE(1,1,1)", "SPRITECREATE(\"new\",1)", "CBGSETG(1,0,0,1)"] {
        Fixture::configure(&format!(r#"
SIF SPRITECREATED("pair") != 1 || SPRITEWIDTH("pair") != 2
    THROW WINAPI sprite query
SIF CBGSETSPRITE("pair",0,0,1) != 1 || CBGCLEAR() != 1
    THROW WINAPI CBG
{expression}
"#), |config| config.text_drawing_mode = TextDrawingMode::WinApi)
            .error("unavailable in WINAPI drawing mode");
    }
}

#[test]
fn title_reset_unloads_dynamic_graphics_and_full_unload_drops_resources() {
    let mut fixture = Fixture::new(r#"
GCREATE(1,1,1)
SPRITECREATE("dynamic",1)
CBGSETG(1,0,0,5)
"#);
    fixture.wait();
    assert!(fixture.process.contents().graphics(1).unwrap().is_created());
    assert_eq!(fixture.process.contents().sprite_size("dynamic"), Some((1,1)));
    assert_eq!(fixture.process.cbg().entries()[0].zdepth,5);
    fixture.process.goto_title();
    assert!(fixture.process.contents().graphics(1).is_none());
    assert_eq!(fixture.process.contents().sprite_size("dynamic"), None);
    fixture.process.contents_mut().graphics_mut(1).g_create(1, 1).unwrap();
    assert_eq!(fixture.process.contents().sprite_size("dynamic"), None);
    assert_eq!(fixture.process.contents().sprite_size("pair"),Some((2,1)));
    assert_eq!(fixture.process.cbg().entries().len(),2);
    fixture.process.unload_all_contents();
    assert_eq!(fixture.process.cbg().entries().len(),1);
    assert!(fixture.process.contents().graphics(1).is_none());
    for name in ["pair","bmp","cycle","dynamic"] {
        assert!(fixture.process.contents().sprite(name).is_none());
    }
}

#[test]
fn wave4_parity_remediations() {
    // H1: GDISPOSE + GCREATE revives SpriteG; H2: #FUNCTION PRINT_IMG & HTML_PRINT resolve sprites;
    // M1: SPRITECREATE checks far edge X+W/Y+H only; M3/M4/M5/M6: CBG CSV survival, cbg_hit_test,
    // dest_base_pos & unclipped sprite PNG; L6: timer norm (>=10); L8: signed dest_w.
    let dir = TempDir::new();
    let saves = TempDir::new();
    for sub in ["csv", "erb", "resources"] {
        fs::create_dir(dir.0.join(sub)).unwrap();
    }
    fs::write(dir.0.join("csv/GAMEBASE.CSV"), "\u{feff}コード,99\n").unwrap();
    let mut dot = GraphicsImage::new(0);
    dot.g_create(2, 1).unwrap();
    dot.g_set_color(0xffff_00ff, 0, 0);
    dot.g_set_color(0xff00_ffff, 1, 0);
    dot.g_save_png(dir.0.join("resources/dot.png")).unwrap();
    fs::write(dir.0.join("resources/s.csv"), "SHIFTSPR,dot.png,0,0,2,1,5,-2\n").unwrap();
    fs::write(dir.0.join("erb/test.erb"), r#"
@SYSTEM_TITLE
LOCAL = FN_IMG()
GCREATE 1, 10, 10
GCLEAR 1, 0xFF010203
SPRITECREATE "reborn", 1
GDISPOSE 1
SIF SPRITECREATED("reborn") != 0
    THROW disposed_still_active
GCREATE 1, 10, 10
GCLEAR 1, 0xFF445566
SIF SPRITECREATED("reborn") != 1 || SPRITEGETCOLOR("reborn", 0, 0) != 0xFF445566
    THROW gcreate_did_not_revive
SPRITECREATE "over", 1, -5, 0, 10, 5
SIF SPRITEWIDTH("over") != 10 || SPRITECREATED("over") != 1
    THROW m1_negative_start_rejected
GCREATE 2, 2, 2
GSETCOLOR 2, 0xFF00004D, 0, 0
CBGSETBMAPG 2
CBGSETSPRITE "SHIFTSPR", 1, 2, 10
CBGSETG 1, 0, 0, 5
SETANIMETIMER 5
WAIT

@FN_IMG
#FUNCTION
PRINT_IMG "SHIFTSPR"
PRINTL
HTML_PRINT "<img src='SHIFTSPR' width='-150'>"
RETURNF 1
"#).unwrap();

    let mut game = RuntimeGame::load_from_dir(&dir.0, Some(saves.0.clone()), false, false).unwrap();
    game.config.text_drawing_mode = TextDrawingMode::Graphics;
    let capture = Capture::default();
    let events = Rc::clone(&capture.events);
    let mut process = Process::new(game, Box::new(capture));
    process.begin_title().unwrap();
    let RunOutcome::WaitInput(_) = process.run(10_000).unwrap() else {
        panic!("expected WaitInput");
    };
    let lines: Vec<_> = events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            FrontendEvent::PrintLines(ls) => Some(ls.clone()),
            _ => None,
        })
        .flatten()
        .skip(1) // the "Now Loading..." load label line
        .collect::<Vec<_>>();
    let DisplayPart::Image(img1) = &lines[0].buttons[0].parts[0] else {
        panic!("expected resolved image from PRINT_IMG in #FUNCTION");
    };
    assert!(!img1.missing);
    assert!(img1.dest_w > 0);
    let DisplayPart::Image(img2) = &lines[1].buttons[0].parts[0] else {
        panic!("expected resolved image from HTML_PRINT in #FUNCTION");
    };
    assert!(!img2.missing);
    assert!(img2.dest_w < 0);

    assert_eq!(process.cbg_hit_test(0, 98, 100), 0x4D);
    assert_eq!(process.cbg_hit_test(1, 98, 100), -1);
    let png_bytes = process.contents_mut().render_sprite_png("SHIFTSPR", 0).unwrap();
    let decoded_path = dir.0.join("decoded.png");
    fs::write(&decoded_path, &png_bytes).unwrap();
    let decoded = emuera_content::load_image_from_path(&decoded_path).unwrap();
    assert_eq!((decoded.width(), decoded.height()), (2, 1));
    assert_eq!(decoded.get_pixel(0, 0).0, [255, 0, 255, 255]);
    assert_eq!(decoded.get_pixel(1, 0).0, [0, 255, 255, 255]);
    {
        let evs = events.borrow();
        let last_cbg = evs.iter().rev().find_map(|e| match e {
            FrontendEvent::UpdateCbg(s) => Some(s),
            _ => None,
        }).unwrap();
        assert_eq!(last_cbg.layers[0].dest_base_pos, (5, -2));
        assert_eq!(last_cbg.layers[1].dest_base_pos, (0, 0));
        assert!(evs.contains(&FrontendEvent::SetAnimeTimer(10)));
    }

    process.goto_title();
    let evs = events.borrow();
    let after_title = evs.iter().rev().find_map(|e| match e {
        FrontendEvent::UpdateCbg(s) => Some(s),
        _ => None,
    }).unwrap();
    assert!(!after_title.has_button_map);
    assert_eq!(after_title.layers.len(), 2);
    assert_eq!((after_title.layers[0].width, after_title.layers[0].height), (2, 1));
    assert_eq!((after_title.layers[1].width, after_title.layers[1].height), (0, 0));
}
