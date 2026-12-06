use emuera_console::html::{
    display_lines_to_html, escape, html_tag_split, html_to_display_lines, html_to_plain_text,
    unescape,
};
use emuera_console::*;
use emuera_core::{RgbColor, lookup_named_color};

fn config() -> ConsoleConfig {
    ConsoleConfig {
        font_size: 20,
        drawable_width: 40,
        ..ConsoleConfig::default()
    }
}

fn parse(html: &str, cfg: &ConsoleConfig) -> Vec<DisplayLine> {
    html_to_display_lines(html, &MonospaceStringMeasure::default(), cfg, 7).unwrap()
}

#[test]
fn html_tags_preserve_display_metadata_and_entities() {
    let cfg = config();
    let lines = parse(
        "<p align='left'><nobr><!-- skip --><button value='42' title='A&amp;B' pos='25'><font face='Test' color='Red' bcolor='#123456'><b><i><u><s>&nbsp;&#65;&#x42;</s></u></i></b></font></button><nonbutton title='hint' pos='200'>x</nonbutton></nobr></p>",
        &cfg,
    );
    let button = &lines[0].buttons[0];
    assert!(button.is_button && button.is_integer && button.point_x_locked);
    assert_eq!((button.input_int, button.relative_point_x), (42, 25));
    assert_eq!(button.title.as_deref(), Some("A&B"));
    let DisplayPart::Text(part) = &button.parts[0] else {
        panic!("expected styled text");
    };
    assert_eq!(part.text, " AB");
    assert_eq!(part.style.font_name.as_deref(), Some("Test"));
    assert_eq!(part.style.font_style, 15);
    assert_eq!(lookup_named_color("Red"), Some(0xff0000));
    assert_eq!(part.style.color, RgbColor::new(255, 0, 0));
    assert_eq!(part.style.button_color, RgbColor::new(0x12, 0x34, 0x56));
    let hint = &lines[0].buttons[1];
    assert!(!hint.is_button && hint.point_x_locked);
    assert_eq!(hint.title.as_deref(), Some("hint"));
    assert_eq!(hint.relative_point_x, 200);

    for (align, expected) in [
        ("left", DisplayLineAlignment::Left),
        ("center", DisplayLineAlignment::Center),
        ("right", DisplayLineAlignment::Right),
    ] {
        let lines = parse(&format!("<p align='{align}'>a<br>b</p>"), &cfg);
        assert_eq!(lines.iter().map(DisplayLine::to_plain_text).collect::<Vec<_>>(), ["a", "b"]);
        assert!(lines.iter().all(|line| line.align == expected && line.is_logical_line));
    }

    let lines = parse("<img src='pic' srcb='hover' height='150' width='-20' ypos='5'><shape type='rect' param='0,0,100,50' color='#00FF00' bcolor='Blue'>", &cfg);
    let parts: Vec<_> = lines.iter().flat_map(|line| &line.buttons).flat_map(|button| &button.parts).collect();
    let [DisplayPart::Image(image), DisplayPart::Shape(shape)] = parts.as_slice() else {
        panic!("expected image and shape");
    };
    assert_eq!(image.resource_name, "pic");
    assert_eq!(image.button_resource_name.as_deref(), Some("hover"));
    assert_eq!((image.raw_height, image.raw_width, image.raw_ypos), (150, -20, 5));
    assert_eq!(shape.kind, ShapeKind::Rect);
    assert_eq!(shape.params, [0, 0, 100, 50]);
    assert_eq!(shape.color, RgbColor::new(0, 255, 0));
    assert_eq!(shape.button_color, RgbColor::new(0, 0, 255));
}

#[test]
fn html_text_helpers_and_invalid_markup() {
    assert_eq!(unescape(&escape("<>&\"'")).unwrap(), "<>&\"'");
    assert_eq!(unescape("&nbsp;&#65;&#x42;").unwrap(), " AB");
    assert_eq!(html_to_plain_text("a<b>b</b>&amp;").unwrap(), "ab&");
    assert_eq!(html_tag_split("a<br><b>x</b>").unwrap(), ["a", "<br>", "<b>", "x", "</b>"]);
    assert!(html_tag_split("a<b").is_none());
    for html in [
        "<button value='1' pos='10'>x</button>",
        "<p align='right'><nobr><button value='1' pos='10'>x</button></nobr></p>",
        "<b>x",
        "<font color='#GG0000'>x</font>",
        "<font color='unknown-color'>x</font>",
        "<nobr><nobr>x</nobr></nobr>",
    ] {
        assert!(html_to_display_lines(html, &MonospaceStringMeasure::default(), &config(), 0).is_err(), "{html}");
    }
}

#[test]
fn buttons_preserve_signed_64_bit_values() {
    for value in [i64::MAX, i64::MIN + 1, 5_000_000_000] {
        let text = format!("[{value}] choice");
        let primitives = split_button(&text);
        assert_eq!(primitives.len(), 1);
        assert!(primitives[0].can_select);
        assert_eq!(primitives[0].input, value);
        let lines = parse(&format!("<nobr><button value='{value}'>choice</button></nobr>"), &config());
        let button = &lines[0].buttons[0];
        assert!(button.is_button && button.is_integer);
        assert_eq!(button.input_int, value);
    }
}

#[test]
fn buffer_caps_text_and_coalesces_styles() {
    let cfg = config();
    let style = StringStyle::from_config(&cfg);
    let mut buffer = PrintStringBuffer::new(cfg);
    buffer.append_text(&"a".repeat(1999), style.clone(), false, 0);
    buffer.append_text("bDROP", style.clone(), false, 0);
    buffer.append_text("ignored", style, false, 0);
    let lines = buffer.flush_single_line(&MonospaceStringMeasure::default(), false);
    let parts = &lines[0].buttons[0].parts;
    assert_eq!(parts.len(), 1);
    let text = lines[0].to_plain_text();
    assert_eq!(&text[..2000], format!("{}b", "a".repeat(1999)));
    assert!(text[2000..].contains("2000"));
    assert!(!text.contains("DROP") && !text.contains("ignored"));
}

#[test]
fn buffer_wraps_buttons_and_preserves_locked_positions() {
    let measure = MonospaceStringMeasure::default();
    for (button_wrap, legacy, selectable, expected) in [
        (false, false, true, ["abcd", "ef"]),
        (true, false, true, ["abc", "def"]),
        (true, false, false, ["abcd", "ef"]),
        (true, true, false, ["abc", "def"]),
    ] {
        let cfg = ConsoleConfig {
            button_wrap,
            compati_linefeed_as_1739: legacy,
            ..config()
        };
        let mut buffer = PrintStringBuffer::new(cfg.clone());
        let style = StringStyle::from_config(&cfg);
        buffer.append_plain_text("abc", style.clone());
        if selectable {
            buffer.append_button_int("def", 1, style, 0);
        } else {
            buffer.append_button_str("def", "", style, 0);
        }
        let mut lines = buffer.flush_single_line(&measure, false);
        let mut buttons = std::mem::take(&mut lines[0].buttons);
        buttons[1].is_button = selectable;
        let lines = buttons_to_display_lines(buttons.into_iter().map(Some).collect(), &measure, &cfg, false, false);
        assert_eq!(lines.iter().map(DisplayLine::to_plain_text).collect::<Vec<_>>(), expected);
        assert!(lines[0].is_logical_line && !lines[1].is_logical_line);
    }
    let cfg = ConsoleConfig { button_wrap: true, ..config() };
    let mut locked = parse("<nobr><nonbutton pos='150'>ab</nonbutton></nobr>", &cfg)[0].buttons[0].clone();
    locked.is_button = true;
    let lines = buttons_to_display_lines(vec![Some(locked)], &measure, &cfg, false, false);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].buttons[0].point_x_locked);
    assert_eq!(lines[0].buttons[0].point_x, 30);
    assert!(!lines[1].buttons[0].point_x_locked);
}

#[test]
fn console_replaces_and_trims_complete_logical_lines() {
    let mut console = VirtualConsole::with_config(ConsoleConfig { max_log: 4, ..config() });
    let rows = |console: &VirtualConsole| {
        console.display_lines().iter().map(DisplayLine::to_plain_text).collect::<Vec<_>>()
    };
    console.print("abcdefgh");
    console.new_line();
    console.print("ijklmnop");
    console.new_line();
    assert_eq!(rows(&console), ["abcd", "efgh", "ijkl", "mnop"]);
    console.print_temporary_line("once");
    assert_eq!(rows(&console), ["ijkl", "mnop", "once"]);
    console.print_temporary_line("next");
    assert_eq!(rows(&console), ["ijkl", "mnop", "next"]);
    assert!(matches!(console.frontend_events().last(), Some(FrontendEvent::ReuseLastLine(_))));
    console.print("qrstuv");
    console.new_line();
    assert_eq!(rows(&console), ["ijkl", "mnop", "qrst", "uv"]);
    console.delete_line(1);
    assert_eq!(rows(&console), ["ijkl", "mnop"]);
    assert_eq!(console.logical_line_count(), 2);
    assert!(!console.display_lines()[1].is_logical_line);
}

#[test]
fn console_bars_html_and_frontend_events_roundtrip() {
    let cfg = config();
    let mut console = VirtualConsole::with_config(cfg.clone());
    console.set_st_bar(Some("-".into()));
    assert_eq!(console.get_st_bar("ab"), "abab");
    assert!(console.print_custom_bar("").is_err());
    console.set_use_user_style(true);
    console.set_font_style(FontStyleFlags::BOLD);
    console.print_custom_bar("ab").unwrap();
    console.new_line();
    console.print_bar();
    console.new_line();
    assert_eq!(console.font_style(), FontStyleFlags::BOLD);
    let lines = console.display_lines();
    assert_eq!(lines[0].to_plain_text(), "abab");
    assert_eq!(lines[1].to_plain_text(), "----");
    let DisplayPart::Text(part) = &lines[0].buttons[0].parts[0] else {
        panic!("expected a styled bar");
    };
    assert_eq!(part.style.font_style, FontStyleFlags::REGULAR);
    let wrapped = display_lines_to_html(lines, true, &cfg);
    let fragments = display_lines_to_html(lines, false, &cfg);
    assert!(wrapped.starts_with("<p align='left'><nobr>"));
    assert!(wrapped.ends_with("</nobr></p>"));
    assert!(!fragments.contains("<p") && !fragments.contains("<nobr>"));
    assert_eq!(parse(&wrapped, &cfg).iter().map(DisplayLine::to_plain_text).collect::<Vec<_>>(), ["abab", "----"]);
    let json = serde_json::to_string(&lines[0]).unwrap();
    assert_eq!(serde_json::from_str::<DisplayLine>(&json).unwrap(), lines[0]);
    for event in console.frontend_events() {
        let json = serde_json::to_string(event).unwrap();
        assert_eq!(&serde_json::from_str::<FrontendEvent>(&json).unwrap(), event);
    }
}

#[test]
fn wave4_parity_regressions_in_virtual_console() {
    let mut cfg = ConsoleConfig {
        drawable_width: 400,
        ..config()
    };
    cfg.print_c_length = 4;
    cfg.print_c_per_line = 2;
    let mut console = VirtualConsole::with_config(cfg.clone());

    // H1 + H2: multi-call button join + shared generation per wait.
    console.set_use_user_style(true);
    console.print("[1] ");
    console.set_color(RgbColor::new(10, 20, 30));
    console.print("Item");
    console.new_line();
    assert_eq!(console.display_lines()[0].buttons.len(), 1);
    assert!(console.display_lines()[0].buttons[0].is_button);
    assert_eq!(console.display_lines()[0].buttons[0].generation, 0);

    // H3: full-width brackets stay plain text.
    console.reset_color();
    console.print("［1］ a  ［2］ b");
    console.new_line();
    assert!(console.display_lines()[1].buttons.iter().all(|b| !b.is_button));

    // H4: print_c never inserts implicit line breaks.
    console.print_c("a", false);
    console.print_c("b", false);
    console.print_c("c", false);
    assert_eq!(console.logical_line_count(), 2);
    console.new_line();
    assert_eq!(console.logical_line_count(), 3);

    // M1: empty new_line emits single space; M3: fore_color clears color_changed.
    console.set_color(cfg.fore_color);
    console.new_line();
    assert_eq!(
        console.html_get_printed_str(0).unwrap(),
        "<p align='left'><nobr> </nobr></p>"
    );

    // M6: clear_display keeps unflushed pending text.
    console.print("pending");
    console.clear_display();
    assert!(!console.line_is_empty());
    console.new_line();
    assert_eq!(console.plain_lines(), ["pending"]);
}


struct OneSprite;
impl SpriteLookup for OneSprite {
    fn sprite_size(&self, name: &str) -> Option<(i32, i32)> {
        (name == "spr").then_some((40, 20))
    }
}

fn first_image(line: &DisplayLine) -> &ImagePart {
    for button in &line.buttons {
        for part in &button.parts {
            if let DisplayPart::Image(img) = part {
                return img;
            }
        }
    }
    panic!("no image part");
}

#[test]
fn html_img_uses_sprite_lookup_geometry() {
    let cfg = config();
    let m = MonospaceStringMeasure::default();
    let sprites = OneSprite;
    let lines = html::html_to_display_lines_with_sprites(
        "<img src='spr'>",
        &m,
        &cfg,
        1,
        Some(&sprites),
    )
    .unwrap();
    let img = first_image(&lines[0]);
    assert!(!img.missing);
    assert_eq!(img.width, 40);
    // srcb missing/unknown keeps src dimensions.
    let lines = html::html_to_display_lines_with_sprites(
        "<img src='spr' srcb='nope'>",
        &m,
        &cfg,
        1,
        Some(&sprites),
    )
    .unwrap();
    assert!(!first_image(&lines[0]).missing);
    // Unknown sprite and no lookup both stay "missing".
    let lines = html::html_to_display_lines_with_sprites("<img src='x'>", &m, &cfg, 1, Some(&sprites)).unwrap();
    assert!(first_image(&lines[0]).missing);
    let lines = parse("<img src='spr'>", &cfg);
    assert!(first_image(&lines[0]).missing);

    let mut console = VirtualConsole::with_config(cfg);
    console.print_html_with_sprites("<img src='spr'>", false, Some(&sprites)).unwrap();
    assert!(!first_image(&console.display_lines()[0]).missing);
}

#[test]
fn print_img_with_sprites_and_cbg_event_serialization() {
    let cfg = config();
    let sprites = OneSprite;
    let mut console = VirtualConsole::with_config(cfg);
    console.print_img_with_sprites("spr", Some(&sprites));
    console.new_line();
    console.print_img_with_sprites("other", Some(&sprites));
    console.new_line();
    let lines = console.display_lines();
    assert!(!first_image(&lines[0]).missing);
    assert!(first_image(&lines[1]).missing);

    let snap = CbgViewSnapshot {
        layers: vec![
            CbgLayerView {
                kind: CbgLayerKind::Sprite { name: "spr".into(), button_name: Some("sprb".into()) },
                x: 1,
                y: 2,
                dest_base_pos: (0, 0),
                zdepth: 3,
                is_button: true,
                button_value: 9,
                tooltip: Some("tip".into()),
                width: 40,
                height: 20,
            },
            CbgLayerView {
                kind: CbgLayerKind::Graphics { id: 5 },
                x: 0,
                y: 0,
                dest_base_pos: (0, 0),
                zdepth: -1,
                is_button: false,
                button_value: 0,
                tooltip: None,
                width: 10,
                height: 10,
            },
        ],
        has_button_map: true,
    };
    for event in [FrontendEvent::UpdateCbg(snap), FrontendEvent::SetAnimeTimer(-5)] {
        let json = serde_json::to_string(&event).unwrap();
        assert_eq!(serde_json::from_str::<FrontendEvent>(&json).unwrap(), event);
    }
}

#[test]
fn wave1b_reads_forward_logical_lines_and_preserves_html() {
    let mut console = VirtualConsole::with_config(ConsoleConfig { max_log: 8, ..config() });
    console.print("abcde");
    console.new_line();
    console.print_html("<B>FGHIJ</B>", false).unwrap();
    console.print_html("<i>klmno<br>pq</i>\nrs", false).unwrap();

    assert_eq!(console.get_display_line(0), "abcde");
    assert!(console.display_lines()[0].raw_html.is_none());
    assert_eq!(console.get_display_line(1), "<B>FGHIJ</B>");
    assert_eq!(html_to_plain_text(&console.get_display_line(2)).unwrap(), "klmno");
    assert!(!console.get_display_line(2).contains("<br>"));
    assert_eq!(console.get_display_line(3), "<i>pq</i>");
    assert_eq!(console.get_display_line(4), "rs");
    assert!(console.html_get_printed_str(0).unwrap().contains(">rs<"));
    assert_eq!(console.get_display_line(-1), "");
    assert_eq!(console.get_display_line(5), "");
    assert_eq!(console.get_display_line(i64::MAX), "");

    console.print("next");
    console.new_line();
    assert_eq!(console.get_display_line(0), "");
    assert_eq!(console.get_display_line(1), "<B>FGHIJ</B>");
    assert_eq!(console.get_display_line(5), "next");
}

#[test]
fn wave1b_exposes_html_measurement_and_fragments_on_console() {
    let console = VirtualConsole::with_config(config());
    let input = "AB<b>CD</b>EFG";
    assert_eq!(console.html_string_len(input, true, None).unwrap(), 40);
    assert_eq!(console.html_string_len(input, false, None).unwrap(), 4);
    assert_eq!(console.html_string_lines(input, 3, None).unwrap(), 3);
    assert_eq!(console.html_sub_string(input, 3, 1, None).unwrap(), "<b>D</b>EF");
    assert_eq!(console.html_sub_string(input, 3, 3, None).unwrap(), "");
}

/// Width depends on size and bold so style/size handling is observable: 1px per char per 10px of font size, +1 px/char when bold.
#[derive(Clone, Copy)]
struct StyleMeasure;
impl StringMeasure for StyleMeasure {
    fn measure_text(&self, text: &str, _font_name: &str, font_size: i32, font_style: i64) -> i32 {
        let per = font_size / 10 + if font_style & 1 != 0 { 1 } else { 0 };
        text.chars().count() as i32 * per
    }
    fn clone_box(&self) -> Box<dyn StringMeasure> {
        Box::new(*self)
    }
}

fn wide_config() -> ConsoleConfig {
    ConsoleConfig { font_size: 20, drawable_width: 1000, ..ConsoleConfig::default() }
}

#[test]
fn html_string_len_uses_style_and_size_aware_measure() {
    let cfg = wide_config();
    let len = |html: &str| html::html_string_len(html, true, &StyleMeasure, &cfg, None).unwrap();
    assert_eq!(len("abcd"), 8);
    assert_eq!(len("<b>abcd</b>"), 12);
    assert_eq!(len("ab<b>cd</b>"), 10);
    assert_eq!(len("<button value='1'><b>ab</b></button>cd"), 6 + 4);
    assert_eq!(len("<nonbutton>ab</nonbutton><b>c</b>"), 4 + 3);
}

#[test]
fn html_string_len_counts_img_and_shape_pixels() {
    // img / shape sizes are percentages of the 20px font: width='50' => 10px, rect x=30%,w=5% => 6+1px.
    let cfg = wide_config();
    let len = |html: &str, sprites: Option<&dyn SpriteLookup>| html::html_string_len(html, true, &StyleMeasure, &cfg, sprites).unwrap();
    assert_eq!(len("a<img src='spr'>b", Some(&OneSprite)), 2 + 40 + 2);
    assert_eq!(len("a<img src='spr' width='50'>b", Some(&OneSprite)), 2 + 10 + 2);
    assert_eq!(len("a<img src='spr' height='200'>b", Some(&OneSprite)), 2 + 80 + 2);
    assert_eq!(len("a<shape type='rect' param='30,10,5,5'>b", None), 2 + 7 + 2);
    assert_eq!(len("a<shape type='space' param='7'>b", None), 2 + 1 + 2);
    let cells = html::html_string_len("a<img src='spr'>b", false, &StyleMeasure, &cfg, Some(&OneSprite)).unwrap();
    assert_eq!(cells, (44 + 9) / 10);
}

#[test]
fn html_string_lines_and_substring_account_for_img_width() {
    let cfg = wide_config();
    // Width limit 4 half-width cells = 40px at 20px font (cell = 10px): "ab"(4)+img(40) overflows, so the image wraps.
    let lines = html::html_split_to_width("ab<img src='spr'>cd", 4, &StyleMeasure, &cfg, Some(&OneSprite)).unwrap();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("ab") && lines[1].contains("<img"), "{lines:?}");
}
