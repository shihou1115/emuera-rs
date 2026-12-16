//! HTML printing (`HtmlManager.cs`).
//!
//! Faithful port of Emuera 1.824's "pseudo HTML": `Escape`, `Unescape`, `HtmlTagSplit`,
//! `Html2PlainText`, `Html2DisplayLine` (with `tagAnalyze`, `cssToButton`,
//! `stringToColorInt32`) and `DisplayLine2Html`.
//!
//! Attribute lists are tokenised with the real [`LexicalAnalyzer`] (macros off,
//! assignment and single-quoted strings allowed) exactly like the C# code, so quoting and
//! `\` escapes inside attribute values behave the same.


mod util;
mod div;
mod tags;
mod parse;
mod render;
#[cfg(test)]
mod tests;

pub use emuera_core::html_text::{html_to_plain_text, unescape};
pub use util::{escape, html_tag_split};
pub use parse::{html_to_display_lines, html_string_len, html_split_to_width, html_substring_pair, html_to_display_lines_with_sprites, html_to_button_list_with_sprites};
pub use render::display_lines_to_html;
