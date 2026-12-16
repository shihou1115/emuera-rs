use crate::measure::MonospaceStringMeasure;
use crate::parts::ShapeKind;
use crate::parts::{DisplayButton, DisplayLine, DisplayPart, SpriteLookup, StyledStringPart};
use crate::style::{DivDisplayMode, ConsoleConfig, DisplayLineAlignment, FontStyleFlags};
use emuera_core::html_text::{convert_to_int32, unescape, html_to_plain_text};
use emuera_core::{EmueraError, RgbColor};
use super::util::{dotnet_i32_try_parse, dotnet_i64_try_parse, escape, html_tag_split};
use super::parse::{html_to_display_lines, html_string_len, html_split_to_width, html_to_display_lines_with_sprites, html_to_button_list_with_sprites};
use super::render::{display_lines_to_html};

fn cfg() -> ConsoleConfig {
    ConsoleConfig {
        font_size: 20,
        window_x: 400,
        ..ConsoleConfig::default()
    }
}

#[test]
fn html_measurement_and_split_use_rendered_lines() {
    let measure = MonospaceStringMeasure::default();
    let config = cfg();
    let input = "AB<b>CD</b>EFG";
    assert_eq!(html_string_len(input, true, &measure, &config, None).unwrap(), 70);
    assert_eq!(html_string_len(input, false, &measure, &config, None).unwrap(), 7);
    assert_eq!(html_string_len("A<br>BC", true, &measure, &config, None).unwrap(), 10);
    assert_eq!(html_string_len("", false, &measure, &config, None).unwrap(), 0);
    assert_eq!(
        html_split_to_width(input, 3, &measure, &config, None).unwrap(),
        ["AB<b>C</b>", "<b>D</b>EF", "G"]
    );
    assert!(html_split_to_width("", 0, &measure, &config, None).unwrap().is_empty());
    assert!(html_split_to_width(input, 0, &measure, &config, None).is_err());
}

fn parse(html: &str) -> Result<Vec<DisplayLine>, EmueraError> {
    html_to_display_lines(html, &MonospaceStringMeasure::default(), &cfg(), 5)
}

fn err_msg(r: Result<Vec<DisplayLine>, EmueraError>) -> String {
    match r {
        Err(EmueraError::Code { message, .. }) => message,
        other => panic!("expected code error, got {other:?}"),
    }
}

fn unesc_err(s: &str) -> String {
    match unescape(s) {
        Err(EmueraError::Code { message, .. }) => message,
        other => panic!("expected code error, got {other:?}"),
    }
}

fn all_buttons(lines: &[DisplayLine]) -> Vec<&DisplayButton> {
    lines.iter().flat_map(|l| l.buttons.iter()).collect()
}

fn first_text(lines: &[DisplayLine]) -> &StyledStringPart {
    for b in all_buttons(lines) {
        for p in &b.parts {
            if let DisplayPart::Text(t) = p {
                return t;
            }
        }
    }
    panic!("no text part");
}

// ----- number helpers -----

#[test]
fn dotnet_parsers() {
    assert_eq!(dotnet_i32_try_parse(" 12 "), Some(12));
    assert_eq!(dotnet_i32_try_parse("+7"), Some(7));
    assert_eq!(dotnet_i32_try_parse("-7"), Some(-7));
    assert_eq!(dotnet_i32_try_parse("2147483648"), None);
    assert_eq!(dotnet_i32_try_parse("-2147483648"), Some(i32::MIN));
    assert_eq!(dotnet_i32_try_parse(""), None);
    assert_eq!(dotnet_i32_try_parse("1a"), None);
    assert_eq!(dotnet_i64_try_parse("9223372036854775807"), Some(i64::MAX));
    assert_eq!(dotnet_i64_try_parse("9223372036854775808"), None);
    assert_eq!(convert_to_int32("41", 16), Some(0x41));
    assert_eq!(convert_to_int32("0x41", 16), Some(0x41));
    assert_eq!(convert_to_int32("FFFFFFFF", 16), Some(-1));
    assert_eq!(convert_to_int32("100000000", 16), None);
    assert_eq!(convert_to_int32("-1", 16), None);
    assert_eq!(convert_to_int32("-1", 10), Some(-1));
    assert_eq!(convert_to_int32(" 1", 10), None);
    assert_eq!(convert_to_int32("", 10), None);
}

// ----- escape / unescape -----

#[test]
fn escape_all_specials() {
    assert_eq!(escape("a&b<c>d\"e'f"), "a&amp;b&lt;c&gt;d&quot;e&apos;f");
    assert_eq!(escape("あいう"), "あいう");
    assert_eq!(escape(""), "");
}

#[test]
fn unescape_named_and_numeric() {
    assert_eq!(unescape("plain").unwrap(), "plain");
    assert_eq!(
        unescape("&amp;&gt;&lt;&quot;&apos;&nbsp;").unwrap(),
        "&><\"' "
    );
    assert_eq!(unescape("&AMP;&Lt;").unwrap(), "&<");
    assert_eq!(unescape("x&#65;y&#x42;&#X43;").unwrap(), "xAyBC");
    assert_eq!(unescape("&#x3042;").unwrap(), "あ");
    assert_eq!(unescape("&#xFFFF;").unwrap(), "\u{FFFF}");
    assert_eq!(unescape(&escape("<a href='x'>&")).unwrap(), "<a href='x'>&");
}

#[test]
fn unescape_errors() {
    assert_eq!(unesc_err("a&b"), "'&'に対応する';'がみつかりません");
    assert_eq!(unesc_err("a&;"), "'&'と';'が連続しています");
    assert_eq!(unesc_err("&foo;"), "\"&foo;\"は適切な文字参照ではありません");
    assert_eq!(unesc_err("&#;"), "\"&#;\"は適切な文字参照ではありません");
    assert_eq!(unesc_err("&#xZZ;"), "\"&#xZZ;\"は適切な文字参照ではありません");
    assert_eq!(
        unesc_err("&#x10000;"),
        "\"&#x10000;\"はUnicodeの範囲外です(サロゲートペアは使えません)"
    );
    assert_eq!(
        unesc_err("&#-1;"),
        "\"&#-1;\"はUnicodeの範囲外です(サロゲートペアは使えません)"
    );
    assert!(unesc_err("&#xD800;").contains("範囲外"));
    assert!(unesc_err("&#99999999999;").contains("適切な文字参照ではありません"));
}

// ----- split / plain text -----

#[test]
fn tag_split() {
    assert_eq!(
        html_tag_split("ab<b>cd</b>ef").unwrap(),
        vec!["ab", "<b>", "cd", "</b>", "ef"]
    );
    assert_eq!(html_tag_split("<br><br>").unwrap(), vec!["<br>", "<br>"]);
    assert_eq!(html_tag_split("").unwrap(), Vec::<String>::new());
    assert_eq!(html_tag_split("a<b<c>d").unwrap(), vec!["a", "<b<c>", "d"]);
    assert_eq!(html_tag_split("x>y").unwrap(), vec!["x>y"]);
    assert!(html_tag_split("ab<cd").is_none());
}

#[test]
fn plain_text() {
    assert_eq!(
        html_to_plain_text("<p align='left'>a<b>b</b>&amp;</p>").unwrap(),
        "ab&"
    );
    // greedy [^<]*: runs to the last '>' before the next '<'
    assert_eq!(html_to_plain_text("<a>b>c<d>").unwrap(), "c");
    assert_eq!(html_to_plain_text("<a>b>c").unwrap(), "c");
    assert_eq!(html_to_plain_text("x<y>z>").unwrap(), "x");
    assert_eq!(html_to_plain_text("a<b").unwrap(), "a<b");
    assert_eq!(html_to_plain_text("あ<i>い</i>").unwrap(), "あい");
    assert!(html_to_plain_text("&bad;").is_err());
}

// ----- Html2DisplayLine -----

#[test]
fn simple_text_and_br() {
    let lines = parse("ab<br>cd").unwrap();
    let text: Vec<String> = all_buttons(&lines).iter().map(|b| b.to_plain_text()).collect();
    assert_eq!(text, vec!["ab", "cd"]);
    assert!(parse("").unwrap().is_empty());
}

#[test]
fn newline_is_br_and_cr_is_kept() {
    let lines = parse("a\nb").unwrap();
    let text: Vec<String> = all_buttons(&lines).iter().map(|b| b.to_plain_text()).collect();
    assert_eq!(text, vec!["a", "b"]);
    let lines = parse("a\r\nb").unwrap();
    assert_eq!(all_buttons(&lines)[0].to_plain_text(), "a\r");
}

#[test]
fn comments_are_stripped() {
    let lines = parse("a<!-- <b> x -->b").unwrap();
    assert_eq!(lines[0].to_plain_text(), "ab");
    assert_eq!(
        err_msg(parse("a<!-- open")),
        "コメンdト終了タグ\"-->\"がみつかりません"
    );
}

#[test]
fn entities_in_text() {
    assert_eq!(parse("&lt;x&gt;").unwrap()[0].to_plain_text(), "<x>");
    assert!(err_msg(parse("&zz;")).contains("適切な文字参照"));
}

#[test]
fn font_styles() {
    let lines = parse("<b><i><u><s>x</s></u></i></b>").unwrap();
    assert_eq!(first_text(&lines).style.font_style, 15);
    assert_eq!(err_msg(parse("<b><b>x</b></b>")), "<b>が二重に使われています");
    assert_eq!(err_msg(parse("x</i>")), "</i>の前に<i>がありません");
    assert_eq!(err_msg(parse("<u>x")), "閉じられていないタグがあります");
    assert_eq!(err_msg(parse("<b x='1'>")), "<b>タグにに属性が設定されています");
    assert_eq!(err_msg(parse("<br x='1'>")), "<br>タグにに属性が設定されています");
}

#[test]
fn font_tag_colors_and_inheritance() {
    let c = cfg();
    let lines = parse("<font color='#FF0000' face='Foo'><font bcolor='blue'>x</font></font>")
        .unwrap();
    let t = first_text(&lines);
    assert_eq!(t.style.color, RgbColor::new(255, 0, 0));
    assert!(t.style.color_changed);
    assert_eq!(t.style.button_color, RgbColor::new(0, 0, 255));
    assert_eq!(t.style.font_name.as_deref(), Some("Foo"));
    let plain = parse("x").unwrap();
    let p = first_text(&plain);
    assert_eq!(p.style.color, c.fore_color);
    assert!(!p.style.color_changed);
    assert_eq!(p.style.font_name.as_deref(), Some(c.font_name.as_str()));
    let named = parse("<font color='Red'>x</font>").unwrap();
    assert_eq!(first_text(&named).style.color, RgbColor::new(255, 0, 0));
}

#[test]
fn font_tag_errors() {
    assert_eq!(err_msg(parse("<font>x</font>")), "<font>タグに属性が設定されていません");
    assert_eq!(err_msg(parse("x</font>")), "</font>の前に<font>がありません");
    assert_eq!(
        err_msg(parse("<font color='red' color='blue'>x</font>")),
        "<font>タグにcolor属性が2度以上指定されています"
    );
    assert_eq!(
        err_msg(parse("<font size='3'>x</font>")),
        "<font>タグの属性名sizeは解釈できません"
    );
    assert_eq!(
        err_msg(parse("<font color='transparent'>x</font>")),
        "無色透明(Transparent)は色として指定できません"
    );
    assert_eq!(
        err_msg(parse("<font color='FF0000'>x</font>")),
        "指定された色名\"FF0000\"は無効な色名です(16進数で色を指定する場合には数値の前に#が必要です)"
    );
    assert_eq!(
        err_msg(parse("<font color='nocolor'>x</font>")),
        "指定された色名\"nocolor\"は無効な色名です"
    );
    assert_eq!(
        err_msg(parse("<font color='#1000000'>x</font>")),
        "1000000は数値として解釈できません"
    );
    assert_eq!(
        err_msg(parse("<font color='#GG'>x</font>")),
        "GGは数値として解釈できません"
    );
    assert_eq!(
        err_msg(parse("<font color=''>x</font>")),
        "色を表す単語又は#RRGGBB値が必要です"
    );
    assert!(err_msg(parse("<font color=red>x</font>")).contains("タグ解析中にエラー"));
}

#[test]
fn p_alignment() {
    let c = cfg();
    let lines = parse("<p align='right'>abcd</p>").unwrap();
    assert_eq!(lines[0].align, DisplayLineAlignment::Right);
    assert_eq!(lines[0].buttons[0].point_x, c.window_x - 40);
    let lines = parse("<p align='CENTER'>ab").unwrap();
    assert_eq!(lines[0].align, DisplayLineAlignment::Center);
    assert_eq!(err_msg(parse("<p>x")), "<p>タグに属性が設定されていません");
    assert_eq!(err_msg(parse("x<p align='left'>")), "<p>が行頭以外で使われています");
    assert_eq!(err_msg(parse("<nobr><p align='left'>")), "<p>が2度以上使われています");
    assert_eq!(err_msg(parse("<p align='top'>x")), "属性値topは解釈できません");
    assert_eq!(err_msg(parse("<p valign='top'>x")), "<p>タグの属性名valignは解釈できません");
    assert!(err_msg(parse("<p align='left' x='y'>x")).contains("タグ解析中にエラー"));
    assert_eq!(err_msg(parse("x</p>")), "</p>の前に<p>がありません");
    assert_eq!(
        err_msg(parse("<p align='left'>x</p></p>")),
        "</p>の前に<p>がありません"
    );
    assert_eq!(
        err_msg(parse("<p align='left'>x</p>y")),
        "</p>の後にテキストがあります"
    );
}

#[test]
fn nobr_rules() {
    assert!(parse("<nobr>abc</nobr>").is_ok());
    assert_eq!(err_msg(parse("a<nobr>")), "<nobr>が行頭以外で使われています");
    assert_eq!(err_msg(parse("<nobr><nobr>")), "<nobr>が2度以上使われています");
    assert_eq!(err_msg(parse("<nobr x='1'>")), "<nobr>タグに属性が設定されています");
    assert_eq!(err_msg(parse("x</nobr>")), "</nobr>の前に<nobr>がありません");
    assert_eq!(
        err_msg(parse("<nobr>x</nobr>y")),
        "</nobr>の後にテキストがあります"
    );
}

#[test]
fn buttons_int_str_and_64bit() {
    let lines = parse("a<button value='12'>b</button><button value='go'>c</button>").unwrap();
    let bs = all_buttons(&lines);
    assert_eq!(bs.len(), 3);
    assert!(!bs[0].is_button);
    assert!(bs[1].is_button && bs[1].is_integer);
    assert_eq!(bs[1].input_int, 12);
    assert_eq!(bs[1].input_str.as_deref(), Some("12"));
    assert_eq!(bs[1].generation, 5);
    assert!(bs[2].is_button && !bs[2].is_integer);
    assert_eq!(bs[2].input_str.as_deref(), Some("go"));

    let big = parse("<button value='9223372036854775807'>x</button>").unwrap();
    let b = all_buttons(&big)[0];
    assert!(b.is_integer);
    assert_eq!(b.input_int, i64::MAX);
    let neg = parse("<button value=' -5000000000 '>x</button>").unwrap();
    let b = all_buttons(&neg)[0];
    assert!(b.is_integer);
    assert_eq!(b.input_int, -5_000_000_000);
    assert_eq!(b.input_str.as_deref(), Some(" -5000000000 "));
    let over = parse("<button value='9223372036854775808'>x</button>").unwrap();
    assert!(!all_buttons(&over)[0].is_integer);

    let esc = parse("<button value='&lt;&amp;' title='t&quot;'>x</button>").unwrap();
    let b = all_buttons(&esc)[0];
    assert_eq!(b.input_str.as_deref(), Some("<&"));
    assert_eq!(b.title.as_deref(), Some("t\""));

    let novalue = parse("<button title='tt'>x</button>").unwrap();
    let b = all_buttons(&novalue)[0];
    assert!(!b.is_button);
    assert_eq!(b.title.as_deref(), Some("tt"));
}

#[test]
fn generation_is_not_advanced() {
    let lines = html_to_display_lines(
        "<button value='1'>x</button>",
        &MonospaceStringMeasure::default(),
        &cfg(),
        42,
    )
    .unwrap();
    assert_eq!(all_buttons(&lines)[0].generation, 42);
}

#[test]
fn nonbutton_and_button_errors() {
    let lines = parse("<nonbutton title='hint'>x</nonbutton>").unwrap();
    let b = all_buttons(&lines)[0];
    assert!(!b.is_button);
    assert_eq!(b.title.as_deref(), Some("hint"));
    assert!(parse("<nonbutton>x</nonbutton>").is_ok());
    assert_eq!(
        err_msg(parse("<nonbutton value='1'>x</nonbutton>")),
        "<nonbutton>タグにvalue属性が設定されています"
    );
    assert_eq!(
        err_msg(parse("<button value='1'><button value='2'>")),
        "<button>又は<nonbutton>が入れ子にされています"
    );
    assert_eq!(
        err_msg(parse("<button value='1' value='2'>x</button>")),
        "<button>タグにvalue属性が2度以上指定されています"
    );
    assert_eq!(
        err_msg(parse("<button title='1' title='2'>x</button>")),
        "<button>タグにtitle属性が2度以上指定されています"
    );
    assert_eq!(
        err_msg(parse("<button foo='1'>x</button>")),
        "<button>タグの属性名fooは解釈できません"
    );
    assert_eq!(err_msg(parse("x</button>")), "</button>の前に<button>がありません");
    assert_eq!(
        err_msg(parse("<nonbutton>x</button>")),
        "</button>の前に<button>がありません"
    );
    assert_eq!(
        err_msg(parse("<button value='1'>x</nonbutton>")),
        "</nonbutton>の前に<nonbutton>がありません"
    );
    assert_eq!(err_msg(parse("<button value='1'>x")), "閉じられていないタグがあります");
}

#[test]
fn pos_attribute_constraints() {
    let c = cfg();
    let lines = parse("<nobr>a<nonbutton pos='200'>b</nonbutton>").unwrap();
    let b = all_buttons(&lines)[1];
    assert!(b.point_x_locked);
    assert_eq!(b.relative_point_x, 200);
    assert_eq!(b.point_x, 200 * c.font_size / 100);
    assert_eq!(
        err_msg(parse("<button value='1' pos='10'>b</button>")),
        "<nobr>が設定されていない行ではpos属性は使用できません"
    );
    assert_eq!(
        err_msg(parse("<button value='1' pos='x'>b</button>")),
        "<button>タグのpos属性の属性値が数値として解釈できません"
    );
    assert_eq!(
        err_msg(parse("<button pos='1' pos='2'>b</button>")),
        "<button>タグにpos属性が2度以上指定されています"
    );
}

#[test]
fn pos_requires_left_alignment() {
    // <p> before <nobr> is accepted by the C# checks (it tests FlagNobr only).
    assert_eq!(
        err_msg(parse("<p align='right'><nobr><button value='1' pos='10'>b</button>")),
        "alignがleftでない行ではpos属性は使用できません"
    );
    assert!(parse("<p align='left'><nobr><button value='1' pos='10'>b</button>").is_ok());
}

#[test]
fn img_tag() {
    let lines = parse("<img src='pic' srcb='picb' height='150' width='-20' ypos='5'>").unwrap();
    let p = &all_buttons(&lines)[0].parts[0];
    let DisplayPart::Image(img) = p else {
        panic!("not image")
    };
    assert_eq!(img.resource_name, "pic");
    assert_eq!(img.button_resource_name.as_deref(), Some("picb"));
    assert_eq!((img.raw_height, img.raw_width, img.raw_ypos), (150, -20, 5));
    assert_eq!(err_msg(parse("<img>")), "<img>タグに属性が設定されていません");
    assert_eq!(
        err_msg(parse("<img srcb='a'>")),
        "<img>タグにsrc属性が設定されていません"
    );
    assert_eq!(
        err_msg(parse("<img src='a' src='b'>")),
        "<img>タグにsrc属性が2度以上指定されています"
    );
    assert_eq!(
        err_msg(parse("<img src='a' height='x'>")),
        "<img>タグのheight属性の属性値が数値として解釈できません"
    );
    assert_eq!(
        err_msg(parse("<img src='a' width='1' width='2'>")),
        "<img>タグにwidth属性が2度以上指定されています"
    );
    assert_eq!(
        err_msg(parse("<img src='a' alt='b'>")),
        "<img>タグの属性名altは解釈できません"
    );
}

#[test]
fn shape_tag() {
    let lines = parse("<shape type='rect' param='0, 0, 100, 50' color='#00FF00'>").unwrap();
    let DisplayPart::Shape(s) = &all_buttons(&lines)[0].parts[0] else {
        panic!("not shape")
    };
    assert_eq!(s.kind, ShapeKind::Rect);
    assert_eq!(s.params, vec![0, 0, 100, 50]);
    assert_eq!(s.color, RgbColor::new(0, 255, 0));
    assert!(s.color_changed);
    let lines = parse("<shape type='space' param='100'>").unwrap();
    let DisplayPart::Shape(s) = &all_buttons(&lines)[0].parts[0] else {
        panic!("not shape")
    };
    assert_eq!(s.kind, ShapeKind::Space);
    assert!(!s.color_changed);
    assert_eq!(err_msg(parse("<shape>")), "<shape>タグに属性が設定されていません");
    assert_eq!(
        err_msg(parse("<shape type='rect'>")),
        "<shape>タグにparam属性が設定されていません"
    );
    assert_eq!(
        err_msg(parse("<shape param='1'>")),
        "<shape>タグにtype属性が設定されていません"
    );
    assert_eq!(
        err_msg(parse("<shape type='rect' param='1,a'>")),
        "<shape>タグのparam属性の属性値が数値として解釈できません"
    );
    assert_eq!(
        err_msg(parse("<shape type='a' type='b' param='1'>")),
        "<shape>タグにtype属性が2度以上指定されています"
    );
    assert_eq!(
        err_msg(parse("<shape type='rect' param='1' x='1'>")),
        "<shape>タグの属性名xは解釈できません"
    );
}

#[test]
fn malformed_tags() {
    assert!(err_msg(parse("<unknown>")).contains("タグ解析中にエラー"));
    assert!(err_msg(parse("<>")).contains("タグ解析中にエラー"));
    // C#: Analyse runs on the empty rest and yields an (empty, non-null) collection.
    assert_eq!(err_msg(parse("ab<b")), "<b>タグにに属性が設定されています");
    assert_eq!(err_msg(parse("<font color='red'")), "タグ終端'>'が見つかりません");
    assert_eq!(err_msg(parse("ab</b")), "タグ終端'>'が見つかりません");
    assert_eq!(err_msg(parse("x</div>")), "終了タグ</div>は解釈できません");
    assert!(err_msg(parse("<font color='red' bcolor>x</font>")).contains("タグ解析中"));
}

#[test]
fn double_quoted_attributes() {
    let lines = parse("<button value=\"7\">x</button>").unwrap();
    assert_eq!(all_buttons(&lines)[0].input_int, 7);
}

#[test]
fn wrapping_without_nobr() {
    // 400 px window, 10 px per half-width char: buffer layout decides the lines.
    let long = "a".repeat(10);
    let lines = parse(&long).unwrap();
    assert_eq!(lines.iter().map(DisplayLine::to_plain_text).collect::<String>(), long);
}

// ----- DisplayLine2Html -----

#[test]
fn to_html_empty() {
    assert_eq!(display_lines_to_html(&[], true, &cfg()), "");
}

/// Builds display lines by hand (one line per `<br>`-separated chunk) so these tests do
/// not depend on the buffer's line-breaking.
fn lines_from_chunks(chunks: &[&str], align: DisplayLineAlignment) -> Vec<DisplayLine> {
    let c = cfg();
    chunks
        .iter()
        .map(|chunk| {
            let buttons: Vec<DisplayButton> = all_buttons(&parse(chunk).unwrap())
                .into_iter()
                .cloned()
                .collect();
            let mut line = DisplayLine::new(buttons, true, false);
            line.set_alignment(align, &c);
            line
        })
        .collect()
}

#[test]
fn to_html_plain_and_multiline() {
    let c = cfg();
    let lines = lines_from_chunks(&["a&lt;b", "c"], DisplayLineAlignment::Left);
    assert_eq!(display_lines_to_html(&lines, false, &c), "a&lt;b<br>c");
    assert_eq!(
        display_lines_to_html(&lines, true, &c),
        "<p align='left'><nobr>a&lt;b<br>c</nobr></p>"
    );
    let right = lines_from_chunks(&["x"], DisplayLineAlignment::Right);
    assert_eq!(
        display_lines_to_html(&right, true, &c),
        "<p align='right'><nobr>x</nobr></p>"
    );
}

#[test]
fn to_html_multiline_roundtrip() {
    let c = cfg();
    let lines = lines_from_chunks(
        &["a<button value='1'>b</button>", "<u>c</u>"],
        DisplayLineAlignment::Center,
    );
    let html = display_lines_to_html(&lines, true, &c);
    assert_eq!(
        html,
        "<p align='center'><nobr>a<button value='1'>b</button><br><u>c</u></nobr></p>"
    );
    let again = parse(&html).unwrap();
    let texts: Vec<String> = all_buttons(&again).iter().map(|b| b.to_plain_text()).collect();
    assert_eq!(texts, vec!["a", "b", "c"]);
    assert!(again.iter().all(|l| l.align == DisplayLineAlignment::Center));
}

#[test]
fn to_html_styles_and_buttons() {
    let c = cfg();
    let src = "<p align='center'><nobr><button value='5' title='t&apos;'>\
               <font color='#FF0000' bcolor='#000001' face='Foo'><b><s>x</s></b></font>\
               </button>";
    let lines = parse(src).unwrap();
    let html = display_lines_to_html(&lines, true, &c);
    assert_eq!(
        html,
        "<p align='center'><nobr><button value='5' title='t&apos;'>\
         <font face='Foo' color='#FF0000' bcolor='#000001'><s><b>x</b></s></font>\
         </button></nobr></p>"
    );
}

#[test]
fn to_html_nonbutton_pos_img_shape() {
    let c = cfg();
    let lines = parse(
        "<nobr><nonbutton pos='300'>z</nonbutton><img src='p'><shape type='space' param='10'>",
    )
    .unwrap();
    let html = display_lines_to_html(&lines, false, &c);
    assert_eq!(
        html,
        "<nonbutton pos='300'>z</nonbutton><img src='p'><shape type='space' param='10'>"
    );
}

#[test]
fn html_roundtrip() {
    let c = cfg();
    let src = "<p align='right'><nobr>a<button value='go' title='hi'>\
               <font color='#123456'><i>b</i></font></button>c</nobr></p>";
    let lines = parse(src).unwrap();
    let html = display_lines_to_html(&lines, true, &c);
    assert_eq!(html, src);
    let again = parse(&html).unwrap();
    assert_eq!(display_lines_to_html(&again, true, &c), html);
    assert_eq!(html_to_plain_text(&html).unwrap(), "abc");
}
#[test]
fn div_geometry_children_and_round_trip() {
    let source = "a<div rect='-2px,50,32px,100' depth='-7' display='ABSOLUTE' \
        margin='1px,2px' border='3px' padding='4px' radius='5px' color='Blue' bcolor='Red,Blue'>\
        <!-- </div> <div> --><button value='09' title='a</div><bR>b'>x</button></DIV>b";
    let lines = parse(source).unwrap();
    let [DisplayPart::Text(before), DisplayPart::Div(div), DisplayPart::Text(after)] =
        lines[0].buttons[0].parts.as_slice() else { panic!("{lines:?}") };
    assert_eq!((div.xpos, div.ypos, div.width, div.height, div.depth), (-2, 10, 32, 20, -7));
    assert_eq!(div.display, DivDisplayMode::Absolute);
    assert_eq!(div.box_model.margin.left.resolve_px(20), 2);
    assert_eq!(div.box_model.border_radius.top.resolve_px(20), 5);
    assert_eq!(div.box_model.background_color, Some(RgbColor::new(0, 0, 255)));
    assert_eq!(div.box_model.border_color.left, Some(RgbColor::new(0, 0, 255)));
    assert_eq!(div.point_x, before.point_x + before.width);
    assert_eq!(div.point_x, after.point_x);
    assert_eq!(lines[0].to_plain_text(), "axb");
    let child = &div.children[0].buttons[0];
    assert_eq!((child.is_button, child.input_int, child.generation), (true, 9, 5));
    assert_eq!(child.title.as_deref(), Some("a</div>\nb"));
    let round_trip = parse(&display_lines_to_html(&lines, false, &cfg())).unwrap();
    assert_eq!(round_trip, lines);
}

#[test]
fn div_real_variant_patterns_and_stacking_attributes() {
    // カラム機能(div).ERB: closing quote abuts next attribute name with no whitespace.
    let column_html = "<nobr><div rect='100, -570px, 500, 570px'color='#203040' \
        border='2px' bcolor='#80c0ff' radius='8px' ><button value='0'>[0]</button><br></div></nobr>";
    let lines = parse(column_html).unwrap();
    let [DisplayPart::Div(col_div)] = lines[0].buttons[0].parts.as_slice() else { panic!("{lines:?}") };
    assert_eq!((col_div.xpos, col_div.ypos, col_div.width, col_div.height, col_div.depth), (20, -570, 100, 570, 0));
    assert_eq!(col_div.box_model.background_color, Some(RgbColor::new(0x20, 0x30, 0x40)));
    assert_eq!(col_div.box_model.border_width.top.resolve_px(20), 2);
    assert_eq!(col_div.box_model.border_color.top, Some(RgbColor::new(0x80, 0xC0, 0xFF)));
    assert_eq!(col_div.box_model.border_radius.top.resolve_px(20), 8);
    assert_eq!(col_div.children[0].buttons[0].input_int, 0);

    // eraFL HOUSING_INPUT & HOUSING_DRAW_MAP: abutting quote, depth ordering (smaller = front).
    let housing = parse(
        "<nobr><div rect='120px, 80px, 500, 150'border = '2px' depth='-1' padding = '0' color = '#000000'>Name</div>\
         <div rect='5px, 0px, 600px, 400px' border='2px' bcolor='#C0C0C0' depth='10'>map</div>\
         <div rect='5px, 0px, 600px, 400px' depth='3'>path</div>\
         <div rect='40px, 30px, 90px, 30px' depth='1'><button value='1'>node</button></div></nobr>",
    )
    .unwrap();
    let depths: Vec<i32> = housing[0].buttons.iter().flat_map(|b| &b.parts).filter_map(|p| match p {
        DisplayPart::Div(d) => Some(d.depth),
        _ => None,
    }).collect();
    assert_eq!(depths, [-1, 10, 3, 1]);

    // html_to_button_list_with_sprites accumulates overlapping transparent divs without advancing x.
    let list = html_to_button_list_with_sprites(
        "<div rect='6500, 0, 2000, 2800' depth='0'><button value='1'>A</button></div>\
         <div rect='7100, 0, 2800, 2000' depth='0'> </div>",
        &MonospaceStringMeasure::default(),
        &cfg(),
        1,
        None,
    )
    .unwrap();
    let btns: Vec<_> = list.into_iter().flatten().collect();
    assert_eq!(btns.len(), 1);
    assert_eq!(btns[0].parts.len(), 2);
}

#[test]
fn div_width_controls_wrapping_and_rejects_invalid_tags() {
    let lines = parse("<div size='40px,100' margin='0,4px' padding='0,7px' border='0,3px'>abc</div>").unwrap();
    let DisplayPart::Div(div) = &lines[0].buttons[0].parts[0] else { panic!() };
    assert_eq!(div.children.len(), 3);
    let lines = parse("<div size='1px,100' padding='500px'><p align='right'>abc</p></div>").unwrap();
    let DisplayPart::Div(div) = &lines[0].buttons[0].parts[0] else { panic!() };
    assert_eq!(div.children[0].buttons[0].point_x, 1 - div.children[0].buttons[0].width);
    assert_eq!(
        err_msg(parse("<div size='100,100'><div size='100,100'></div></div>")),
        "<div>\u{30bf}\u{30b0}\u{304c}\u{5165}\u{308c}\u{5b50}\u{306b}\u{3055}\u{308c}\u{3066}\u{3044}\u{307e}\u{3059}"
    );
    for invalid in [
        "<div height='10px'></div>", "<div width='10px'></div>", "<div size='1px,-1px'></div>",
        "<div size='10,10'>", "<div size='10,10' width='10'></div>",
        "<div size='10,10' extra='10'></div>", "<div rect='0,0,10'></div>",
    ] {
        assert!(parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn vvii_font_size_attribute() {
    let c = ConsoleConfig { emuera_net_vvii: true, ..cfg() };
    let parse_vvii = |html: &str| html_to_display_lines(html, &MonospaceStringMeasure::default(), &c, 5);
    let lines = parse_vvii("<font size = '75'>a</font><font face = '' size='30px' foo='1'>b</font>c").unwrap();
    let sizes: Vec<_> = lines[0].buttons.iter().flat_map(|b| &b.parts).map(|p| match p {
        DisplayPart::Text(t) => (t.text.clone(), t.style.font_size),
        other => panic!("{other:?}"),
    }).collect();
    assert_eq!(sizes, [
        ("a".into(), Some(c.font_size * 75 / 100)),
        ("b".into(), Some(30)),
        ("c".into(), None),
    ]);
    // 他のタグの未知属性 (`<img xpos>` など) も無視する。
    assert!(parse_vvii("<img src='x' xpos='0' ypos='10'><button value='1' foo='2'>b</button>").is_ok());
    // EE では従来どおり解釈できない属性。
    assert_eq!(err_msg(parse("<font size='75'>a</font>")), "<font>タグの属性名sizeは解釈できません");
    assert!(parse("<img src='x' xpos='0'>").is_err());
}

#[test]
fn vvii_div_auto_size_nesting_and_lenient_attributes() {
    let c = ConsoleConfig { emuera_net_vvii: true, line_height: 22, ..cfg() };
    let parse_vvii = |html: &str| html_to_display_lines(html, &MonospaceStringMeasure::default(), &c, 5);
    // 幅・高さ省略は中身から決まる。入れ子・ハイフン付き属性・値の無い属性 (`+`) も受け付ける。
    let lines = parse_vvii(
        "<button value='10'><div padding='4px' background_color='#15272C' border_width='1px' \
         hover-background-color='#4CB7A5' + display='absolute-leftbottom' ypos='-100'>\
         <div xpos='8px'>abc</div>de<br>f</div></button>",
    )
    .unwrap();
    let DisplayPart::Div(div) = &lines[0].buttons[0].parts[0] else { panic!("{lines:?}") };
    assert!(div.vvii);
    assert_eq!(div.display, DivDisplayMode::AbsoluteLeftBottom);
    assert_eq!(div.ypos, -20, "ypos without px is a percentage of the font size");
    assert_eq!(div.height, 22 * 2 + 8);
    assert_eq!(div.width, 2 * 10 + 8, "the nested div takes no width in the line");
    assert_eq!(div.box_model.border_color.top, Some(RgbColor::new(255, 255, 255)));
    assert_eq!(div.box_model.hover_background_color, Some(RgbColor::new(0x4C, 0xB7, 0xA5)));
    let DisplayPart::Div(inner) = &div.children[0].buttons[0].parts[0] else { panic!("{div:?}") };
    assert_eq!((inner.xpos, inner.width, inner.height), (8, 30, 22));
    // 明示した幅・高さはそのまま。閉じ忘れは末尾までが中身。
    let lines = parse_vvii("<div width='300px' height='32px'>x").unwrap();
    let DisplayPart::Div(div) = &lines[0].buttons[0].parts[0] else { panic!() };
    assert_eq!((div.width, div.height, div.children.len()), (300, 32, 1));
    // EE の div では従来どおりエラー。
    assert!(parse("<div xpos='8px'>abc</div>").is_err());
}

#[test]
fn vvii_ignores_stray_end_tags_and_div_inherits_style() {
    let c = ConsoleConfig { emuera_net_vvii: true, ..cfg() };
    let parse_vvii = |html: &str| html_to_display_lines(html, &MonospaceStringMeasure::default(), &c, 5);
    // SinEra の ENCOUNT 表示: 未知の </fontsize> と、div の外で開いた <b> を div 内で閉じる。
    let lines = parse_vvii(
        "<b><font size = '300' color = '#FF0000'><div xpos = '10px' display = 'absolute-lefttop'>A</div>\
         <div xpos = '10px' display = 'absolute-lefttop'>B</fontsize></b></div>",
    )
    .unwrap();
    let divs: Vec<_> = lines[0].buttons.iter().flat_map(|b| &b.parts).filter_map(|p| match p {
        DisplayPart::Div(d) => Some(d),
        _ => None,
    }).collect();
    assert_eq!(divs.len(), 2);
    for div in divs {
        let DisplayPart::Text(t) = &div.children[0].buttons[0].parts[0] else { panic!("{div:?}") };
        assert_eq!(t.style.font_size, Some(c.font_size * 3));
        assert!(t.style.font_style & FontStyleFlags::BOLD != 0);
        assert_eq!(t.style.color, RgbColor::new(255, 0, 0));
    }
    assert!(parse_vvii("a</b></font></xyz>b").is_ok());
    assert!(parse_vvii("<b><font color='#FF0000'>a").is_ok());
    // EE では従来どおりエラー。
    assert_eq!(err_msg(parse("a</fontsize>")), "終了タグ</fontsize>は解釈できません");
    assert_eq!(err_msg(parse("a</b>")), "</b>の前に<b>がありません");
    assert_eq!(err_msg(parse("<b>a")), "閉じられていないタグがあります");
}

#[test]
fn clearbutton_scopes_and_tooltips() {
    let lines = parse("<button value='7' title='a<Br>b'>a<clearbutton>b\
        <clearbutton notooltip='TRUE'>c</clearbutton>d</clearbutton>e</button>").unwrap();
    let buttons = all_buttons(&lines);
    assert_eq!(buttons.iter().map(|b| b.is_button).collect::<Vec<_>>(), [true, false, false, false, true]);
    assert_eq!(buttons[1].title.as_deref(), Some("a\nb"));
    assert_eq!((buttons[2].title.as_deref(), buttons[2].input_int, buttons[2].input_str.as_deref()), (None, 0, None));
    assert_eq!(buttons[3].title.as_deref(), Some("a\nb"));
    for invalid in ["</clearbutton>", "<clearbutton>x", "<clearbutton notooltip='yes'>x</clearbutton>"] {
        assert!(parse(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn mixed_image_and_shape_units() {
    struct Sprites;
    impl SpriteLookup for Sprites {
        fn sprite_size(&self, _: &str) -> Option<(i32, i32)> { Some((40, 20)) }
    }
    let lines = html_to_display_lines_with_sprites(
        "<img src='base' srcm='mask' width='125' height='7PX' ypos='-4px'>\
        <shape type='rect' param='10px,5,100px,20px'>",
        &MonospaceStringMeasure::default(), &cfg(), 0, Some(&Sprites),
    ).unwrap();
    let [DisplayPart::Image(image), DisplayPart::Shape(shape)] =
        lines[0].buttons[0].parts.as_slice() else { panic!("{lines:?}") };
    assert_eq!(image.srcm.as_deref(), Some("mask"));
    assert_eq!((image.dest_w, image.dest_h, image.dest_y), (25, 7, -4));
    assert_eq!((shape.rect_w, shape.rect_h, shape.rect_y, shape.orig_x), (100, 20, 1, 10.0));
    assert!(image.alt_text.contains("srcm='mask'"));
    assert!(shape.alt_text.contains("10px, 5, 100px, 20px"));
}

