use emuera_core::{DiagnosticSink, MacroProvider, PositionRef, WarningLevel, Word};

use crate::ident::IdentifierDictionary;

#[derive(Debug, Clone, Copy)]
enum PPFrame {
    SkipStart,
    IfBlock {
        /// Any branch (`[IF]` or previous `[ELSEIF]`) already succeeded in this chain.
        any_taken: bool,
        /// Current branch is active (modulo enclosing frames).
        branch_active: bool,
        in_else: bool,
    },
}

#[derive(Debug, Default)]
pub(crate) struct PPState {
    frames: Vec<PPFrame>,
}

impl PPState {
    pub(crate) fn has_open_frames(&self) -> bool {
        !self.frames.is_empty()
    }

    pub(crate) fn is_skipping(&self) -> bool {
        self.frames.iter().any(|f| match f {
            PPFrame::SkipStart => true,
            PPFrame::IfBlock { branch_active, .. } => !branch_active,
        })
    }

    fn in_skip_start(&self) -> bool {
        matches!(self.frames.last(), Some(PPFrame::SkipStart))
    }

    /// Processes `[SKIPSTART]`, `[SKIPEND]`, `[IF ...]`, `[IF_DEBUG]`, `[IF_NDEBUG]`,
    /// `[ELSEIF ...]`, `[ELSE]`, `[ENDIF]`. Returns `true` if the line was a preprocessor directive.
    pub(crate) fn try_consume(
        &mut self,
        raw_line: &str,
        idents: &IdentifierDictionary,
        debug_mode: bool,
        diag: &mut DiagnosticSink,
        pos: PositionRef<'_>,
    ) -> bool {
        let trimmed = raw_line.trim();
        if !trimmed.starts_with('[') && !trimmed.starts_with(';') {
            return false;
        }
        let stripped = strip_line_comment_respecting_quotes(trimmed, debug_mode);
        let s = stripped.trim();
        if !s.starts_with('[') || !s.ends_with(']') {
            return false;
        }
        let inner_trimmed = s[1..s.len() - 1].trim();
        if inner_trimmed.is_empty() {
            return false;
        }
        let mut parts = inner_trimmed.splitn(2, char::is_whitespace);
        let kw = parts.next().unwrap_or("").to_ascii_uppercase();
        let rest = parts.next().unwrap_or("").trim();

        if self.in_skip_start() {
            if kw == "SKIPEND" {
                self.frames.pop();
            }
            return true;
        }

        match kw.as_str() {
            "SKIPSTART" => {
                self.frames.push(PPFrame::SkipStart);
                true
            }
            "SKIPEND" => {
                diag.warn(
                    "対応する[SKIPSTART]のない[SKIPEND]です",
                    Some(pos.to_owned()),
                    WarningLevel::Error,
                );
                true
            }
            "IF_DEBUG" => {
                if self.is_skipping() {
                    self.frames.push(PPFrame::IfBlock {
                        any_taken: true,
                        branch_active: false,
                        in_else: false,
                    });
                } else {
                    self.frames.push(PPFrame::IfBlock {
                        any_taken: debug_mode,
                        branch_active: debug_mode,
                        in_else: false,
                    });
                }
                true
            }
            "IF_NDEBUG" => {
                if self.is_skipping() {
                    self.frames.push(PPFrame::IfBlock {
                        any_taken: true,
                        branch_active: false,
                        in_else: false,
                    });
                } else {
                    let cond = !debug_mode;
                    self.frames.push(PPFrame::IfBlock {
                        any_taken: cond,
                        branch_active: cond,
                        in_else: false,
                    });
                }
                true
            }
            "IF" => {
                if self.is_skipping() {
                    self.frames.push(PPFrame::IfBlock {
                        any_taken: true,
                        branch_active: false,
                        in_else: false,
                    });
                } else {
                    let cond = eval_pp_macro_cond(rest, idents, diag, pos);
                    self.frames.push(PPFrame::IfBlock {
                        any_taken: cond,
                        branch_active: cond,
                        in_else: false,
                    });
                }
                true
            }
            "ELSEIF" => {
                match self.frames.last_mut() {
                    Some(PPFrame::IfBlock {
                        any_taken,
                        branch_active,
                        in_else,
                    }) => {
                        if *in_else {
                            diag.warn(
                                "[ELSE]の後に[ELSEIF]があります",
                                Some(pos.to_owned()),
                                WarningLevel::Error,
                            );
                            *branch_active = false;
                        } else if *any_taken {
                            *branch_active = false;
                        } else {
                            let cond = eval_pp_macro_cond(rest, idents, diag, pos);
                            *any_taken = cond;
                            *branch_active = cond;
                        }
                    }
                    _ => {
                        diag.warn(
                            "対応する[IF]のない[ELSEIF]です",
                            Some(pos.to_owned()),
                            WarningLevel::Error,
                        );
                    }
                }
                true
            }
            "ELSE" => {
                match self.frames.last_mut() {
                    Some(PPFrame::IfBlock {
                        any_taken,
                        branch_active,
                        in_else,
                    }) => {
                        if *in_else {
                            diag.warn(
                                "[ELSE]が重複しています",
                                Some(pos.to_owned()),
                                WarningLevel::Error,
                            );
                            *branch_active = false;
                        } else {
                            *in_else = true;
                            *branch_active = !*any_taken;
                            *any_taken = true;
                        }
                    }
                    _ => {
                        diag.warn(
                            "対応する[IF]のない[ELSE]です",
                            Some(pos.to_owned()),
                            WarningLevel::Error,
                        );
                    }
                }
                true
            }
            "ENDIF" => {
                match self.frames.pop() {
                    Some(PPFrame::IfBlock { .. }) => {}
                    _ => {
                        diag.warn(
                            "対応する[IF]のない[ENDIF]です",
                            Some(pos.to_owned()),
                            WarningLevel::Error,
                        );
                    }
                }
                true
            }
            _ => false,
        }
    }
}

fn eval_pp_macro_cond(
    cond: &str,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    pos: PositionRef<'_>,
) -> bool {
    let token = cond.trim();
    if token.is_empty() {
        diag.warn(
            "[IF]に条件式がありません",
            Some(pos.to_owned()),
            WarningLevel::Error,
        );
        return false;
    }
    let Some(m) = idents.get_macro(token) else {
        return false;
    };
    if m.has_arguments() {
        diag.warn(
            format!("引数付きマクロ\"{token}\"は[IF]に使用できません"),
            Some(pos.to_owned()),
            WarningLevel::Error,
        );
        return false;
    }
    if m.is_null() {
        return true;
    }
    if m.statement.collection.len() == 1
        && matches!(m.statement.collection[0].word, Word::LiteralInt(0))
    {
        return false;
    }
    true
}

fn strip_line_comment_respecting_quotes(line: &str, debug_mode: bool) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let mut chars = line.char_indices();
    let mut out = None;
    let mut start = 0;
    let mut end = line.len();
    let mut in_double = false;
    while let Some((i, c)) = chars.next() {
        match c {
            '\\' if in_double => { chars.next(); }
            '"' => in_double = !in_double,
            ';' if !in_double => {
                let rest = &line[i..];
                if rest.starts_with(";!;") || rest.starts_with(";^;")
                    || (debug_mode && rest.starts_with(";#;"))
                {
                    out.get_or_insert_with(String::new).push_str(&line[start..i]);
                    chars.next();
                    chars.next();
                    start = i + 3;
                } else {
                    end = i;
                    break;
                }
            }
            _ => {}
        }
    }
    if let Some(mut out) = out {
        out.push_str(&line[start..end]);
        Cow::Owned(out)
    } else {
        Cow::Borrowed(&line[..end])
    }
}

#[cfg(test)]
#[test]
fn preprocessor_active_skip_end_and_quoted_comments() {
    use emuera_core::{Config, ScriptPosition};
    use emuera_data::ConstantData;

    let config = Config::default();
    let idents = IdentifierDictionary::new(&config, &ConstantData::new());
    let mut diag = DiagnosticSink::new(0, false);
    let pos = ScriptPosition::new("sample.erb", 1);
    let mut state = PPState::default();
    assert!(state.try_consume("[SKIPSTART]", &idents, false, &mut diag, pos.as_ref()));
    assert!(state.is_skipping());
    assert!(state.try_consume(" ;!;[SKIPEND]; ignored", &idents, false, &mut diag, pos.as_ref()));
    assert!(!state.is_skipping());

    let quoted = r#"[IF "日\語\";!;"]"#;
    assert!(matches!(strip_line_comment_respecting_quotes(quoted, false), std::borrow::Cow::Borrowed(_)));
    let line = format!("{quoted};^;;#;; comment");
    assert_eq!(strip_line_comment_respecting_quotes(&line, true), quoted);
    assert_eq!(strip_line_comment_respecting_quotes(";#;[ENDIF]", false), "");
}
