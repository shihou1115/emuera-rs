use crate::ast::Expr;
use crate::dim::parse_dim_line;
use crate::eval::restructure;
use crate::ident::IdentifierDictionary;
use crate::instruction::FunctionCode;
use crate::parser::{parse_integer_expression, ParseContext, TermEndWith};
use crate::value::EvalContext;
use emuera_core::{
    DiagnosticSink, EmueraError, LexAnalyzeFlag, LexEndWith, LexOptions, LexicalAnalyzer,
    PositionRef, ScriptPosition, StringStream, WarningLevel,
};
use emuera_data::UserDefinedVarDef;

#[derive(Debug, Clone)]
pub enum SharpDirective {
    Pri,
    Later,
    Only,
    Single,
    Function,
    Functions,
    LocalSize(usize),
    LocalsSize(usize),
    Dim(UserDefinedVarDef),
    DimS(UserDefinedVarDef),
}

#[derive(Debug, Clone)]
pub struct ParsedLabel {
    pub is_dollar: bool,
    pub name: String,
    pub arg_text: String,
    pub warn_msg: Option<String>,
    pub is_error: bool,
}

#[derive(Debug, Clone)]
pub enum ParsedLine {
    Null,
    Label(ParsedLabel),
    Sharp(String),
    Instruction {
        code: FunctionCode,
        raw_arg: String,
    },
    Invalid {
        raw: String,
        message: String,
    },
}

pub(crate) enum BorrowedParsedLine<'a> {
    Null,
    Label(ParsedLabel),
    Sharp(&'a str),
    Instruction {
        code: FunctionCode,
        raw_arg: &'a str,
    },
    Invalid {
        raw: &'a str,
        message: String,
    },
}

fn lex_opts(config: &emuera_core::Config, idents: &IdentifierDictionary, debug_mode: bool) -> LexOptions {
    LexOptions {
        system_allow_full_space: config.system_allow_full_space,
        system_ignore_triple_symbol: config.system_ignore_triple_symbol,
        debug_mode,
        use_macro: idents.use_macro(),
        has_rename_dic: false,
    }
}

/// Parses an ERB `#...` directive line (`LogicalLineParser.ParseSharpLine`).
/// `after_sharp` starts right after `#`.
pub fn parse_sharp_line(
    after_sharp: &str,
    eval_ctx: &mut EvalContext<'_>,
    debug_mode: bool,
) -> Result<SharpDirective, EmueraError> {
    let mut st = StringStream::new(after_sharp);
    let opts = lex_opts(eval_ctx.config, eval_ctx.idents, debug_mode);
    LexicalAnalyzer::skip_white_space(&mut st, &opts);
    let kw = LexicalAnalyzer::read_first_identifier(&mut st, &opts)?;
    let upper = kw.to_ascii_uppercase();
    LexicalAnalyzer::skip_white_space(&mut st, &opts);

    match upper.as_str() {
        "PRI" | "LATER" | "ONLY" | "SINGLE" | "FUNCTION" | "FUNCTIONS" => {
            if !st.eos() && st.current() != ';' {
                eval_ctx.diag.warn(
                    format!("#{upper}の後に余分な文字があります"),
                    eval_ctx.position.map(PositionRef::to_owned),
                    WarningLevel::Warn,
                );
            }
            Ok(match upper.as_str() {
                "PRI" => SharpDirective::Pri,
                "LATER" => SharpDirective::Later,
                "ONLY" => SharpDirective::Only,
                "SINGLE" => SharpDirective::Single,
                "FUNCTION" => SharpDirective::Function,
                "FUNCTIONS" => SharpDirective::Functions,
                _ => unreachable!(),
            })
        }
        "LOCALSIZE" | "LOCALSSIZE" => {
            let pos = eval_ctx.position.map(PositionRef::to_owned);
            let mut wc = LexicalAnalyzer::analyse(
                &mut st,
                LexEndWith::EoL,
                LexAnalyzeFlag::NONE,
                &opts,
                eval_ctx.idents,
                Some((eval_ctx.diag, pos.as_ref())),
            )?;
            if wc.eol() {
                return Err(EmueraError::Code {
                    message: format!("#{upper}に引数が指定されていません"),
                    position: pos,
                });
            }
            let expr = {
                let mut pctx = ParseContext {
                    config: eval_ctx.config,
                    constant: eval_ctx.constant,
                    idents: eval_ctx.idents,
                    diag: eval_ctx.diag,
                    allow_private_vars: eval_ctx.private_var_defs,
                    position: pos.clone(),
                };
                parse_integer_expression(&mut wc, TermEndWith::EOL, &mut pctx)?
            };
            if !wc.eol() {
                return Err(EmueraError::Code {
                    message: format!("#{upper}に余分な引数があります"),
                    position: pos,
                });
            }
            let folded = restructure(expr, eval_ctx)?;
            let Expr::Int(sz) = folded else {
                return Err(EmueraError::Code {
                    message: format!("#{upper}の引数が定数ではありません"),
                    position: pos,
                });
            };
            if !(0..=1_000_000).contains(&sz) {
                return Err(EmueraError::Code {
                    message: format!("#{upper}のサイズ({sz})は0以上1000000以下で指定してください"),
                    position: pos,
                });
            }
            let val = sz as usize;
            Ok(if upper == "LOCALSIZE" {
                SharpDirective::LocalSize(val)
            } else {
                SharpDirective::LocalsSize(val)
            })
        }
        "DIM" | "DIMS" => {
            let is_str = upper == "DIMS";
            let pos = eval_ctx.position.map(PositionRef::to_owned);
            let mut wc = LexicalAnalyzer::analyse(
                &mut st,
                LexEndWith::EoL,
                LexAnalyzeFlag::ALLOW_ASSIGNMENT,
                &opts,
                eval_ctx.idents,
                Some((eval_ctx.diag, pos.as_ref())),
            )?;
            let def = parse_dim_line(&mut wc, is_str, true, pos, eval_ctx)?;
            Ok(if is_str {
                SharpDirective::DimS(def)
            } else {
                SharpDirective::Dim(def)
            })
        }
        _ => Err(EmueraError::Code {
            message: format!("解釈できない#命令\"#{kw}\"です"),
            position: eval_ctx.position.map(PositionRef::to_owned),
        }),
    }
}

/// Parses an `@...` or `$...` label line (`LogicalLineParser.ParseLabelLine`).
pub fn parse_label_line(
    line: &str,
    config: &emuera_core::Config,
    idents: &IdentifierDictionary,
    debug_mode: bool,
) -> Result<ParsedLabel, EmueraError> {
    let opts = lex_opts(config, idents, debug_mode);
    let marker = line.chars().next().unwrap_or('\0');
    let is_dollar = marker == '$';
    let rest = emuera_core::stream::skip_line_white_space(
        line.get(marker.len_utf8()..).unwrap_or(""), &opts,
    );
    let end = rest.find(|c| matches!(c, '(' | '[' | ',' | ';' | ':' | ' ' | '\t' | '\n' | '\0')
        || (c == '　' && opts.system_allow_full_space)).unwrap_or(rest.len());
    let name = rest[..end].to_owned();
    // C# LogicalLineParser.ParseLabelLine: first token after `@`/`$` must be an identifier
    // (empty or digit-leading fails as "関数名が不正であるか存在しません").
    if name.is_empty() || name.as_bytes()[0].is_ascii_digit() {
        let msg = "関数名が不正であるか存在しません".to_owned();
        if is_dollar {
            return Err(EmueraError::code(msg));
        }
        return Ok(ParsedLabel {
            is_dollar: false,
            name: if name.is_empty() { "<Error>".to_owned() } else { name },
            arg_text: String::new(),
            warn_msg: Some(msg),
            is_error: true,
        });
    }
    let (warn_msg, is_error) = idents.check_user_label_name(&name, is_dollar);
    if is_error && let Some(msg) = warn_msg {
        return Err(EmueraError::code(msg));
    }

    let rest = emuera_core::stream::skip_line_white_space(&rest[end..], &opts);
    if is_dollar {
        if !rest.is_empty() && !rest.starts_with(';') {
            return Err(EmueraError::code(format!(
                "ラベル\"${name}\"の後に余分な文字が存在します"
            )));
        }
        return Ok(ParsedLabel {
            is_dollar: true,
            name,
            arg_text: String::new(),
            warn_msg,
            is_error: false,
        });
    }

    let rest = rest.trim_end().to_string();
    Ok(ParsedLabel {
        is_dollar: false,
        name,
        arg_text: rest,
        warn_msg,
        is_error: false,
    })
}

/// Parses a single ERB source line into a structural `ParsedLine` (`LogicalLineParser.ParseLine`).
pub fn parse_line(
    raw: &str,
    config: &emuera_core::Config,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    position: Option<&ScriptPosition>,
    debug_mode: bool,
) -> ParsedLine {
    parse_line_with_pos_ref(
        raw,
        config,
        idents,
        diag,
        position.map(ScriptPosition::as_ref),
        debug_mode,
    )
}

pub(crate) fn parse_line_with_pos_ref(
    raw: &str,
    config: &emuera_core::Config,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    position: Option<PositionRef<'_>>,
    debug_mode: bool,
) -> ParsedLine {
    match parse_line_borrowed(raw, config, idents, diag, position, debug_mode) {
        BorrowedParsedLine::Null => ParsedLine::Null,
        BorrowedParsedLine::Label(lbl) => ParsedLine::Label(lbl),
        BorrowedParsedLine::Sharp(after_sharp) => ParsedLine::Sharp(after_sharp.to_owned()),
        BorrowedParsedLine::Instruction { code, raw_arg } => ParsedLine::Instruction {
            code,
            raw_arg: raw_arg.to_owned(),
        },
        BorrowedParsedLine::Invalid { raw, message } => ParsedLine::Invalid {
            raw: raw.to_owned(),
            message,
        },
    }
}

pub(crate) fn parse_line_borrowed<'a>(
    raw: &'a str,
    config: &emuera_core::Config,
    idents: &IdentifierDictionary,
    diag: &mut DiagnosticSink,
    position: Option<PositionRef<'_>>,
    debug_mode: bool,
) -> BorrowedParsedLine<'a> {
    let mut line = raw.trim_start_matches([' ', '\t']);
    while let Some(rest) = line.strip_prefix('　') {
        if !config.system_allow_full_space {
            diag.warn(
                "行頭に予期しない全角スペースを発見しました(SystemAllowFullSpaceオプションで許可できます)",
                position.map(PositionRef::to_owned),
                WarningLevel::Warn,
            );
            break;
        }
        line = rest.trim_start_matches([' ', '\t']);
    }

    if line.starts_with(";!;") || line.starts_with(";^;") || (debug_mode && line.starts_with(";#;")) {
        line = line[3..].trim_start_matches([' ', '\t']);
        while let Some(rest) = line.strip_prefix('　') {
            if !config.system_allow_full_space {
                diag.warn(
                    "行頭に予期しない全角スペースを発見しました(SystemAllowFullSpaceオプションで許可できます)",
                    position.map(PositionRef::to_owned),
                    WarningLevel::Warn,
                );
                break;
            }
            line = rest.trim_start_matches([' ', '\t']);
        }
    }

    match line.chars().next().unwrap_or('\0') {
        '\0' | '\n' | ';' => return BorrowedParsedLine::Null,
        '@' | '$' => {
            return match parse_label_line(line, config, idents, debug_mode) {
                Ok(lbl) => BorrowedParsedLine::Label(lbl),
                Err(e) => BorrowedParsedLine::Invalid {
                    raw,
                    message: e.to_string(),
                },
            };
        }
        '#' => {
            return BorrowedParsedLine::Sharp(&line[1..]);
        }
        '+' | '-' => {
            if line.starts_with("++") || line.starts_with("--") {
                return BorrowedParsedLine::Instruction {
                    code: FunctionCode::Set,
                    raw_arg: line,
                };
            }
            return BorrowedParsedLine::Invalid {
                raw,
                message: format!("解釈できない行です: {}", line.trim()),
            };
        }
        _ => {}
    }

    let end = line
        .find([
            ' ', '\t', '+', '-', '*', '/', '%', '=', '!', '<', '>', '|', '&', '^', '~', '?',
            '#', ')', '}', ']', ',', ':', '(', '{', '[', '$', '\\', '\'', '"', '@', '.', ';', '　',
        ])
        .unwrap_or(line.len());
    let (cmd, rest) = line.split_at(end);
    let sep = rest.chars().next().unwrap_or('\0');
    if cmd.is_empty() && sep != '　' {
        // C# LexicalAnalyzer.ReadFirstIdentifierWord: a line must start with an identifier
        // (a leading full-width space keeps the SET fallback below).
        return BorrowedParsedLine::Invalid {
            raw,
            message: "不正な文字で行が始まっています".to_owned(),
        };
    }
    if cmd.is_empty() || (sep == '　' && !config.system_allow_full_space) {
        return BorrowedParsedLine::Instruction {
            code: FunctionCode::Set,
            raw_arg: line,
        };
    }

    let mut upper = [0; 64];
    let code = if cmd.bytes().all(|b| !b.is_ascii_lowercase()) {
        FunctionCode::lookup(cmd)
    } else if let Some(buffer) = upper.get_mut(..cmd.len()) {
        buffer.copy_from_slice(cmd.as_bytes());
        buffer.make_ascii_uppercase();
        FunctionCode::lookup(std::str::from_utf8(buffer).expect("ASCII case conversion preserves UTF-8"))
    } else {
        FunctionCode::lookup(&cmd.to_ascii_uppercase())
    };
    if let Some(code) = code
        && (!code.is_llm_opt_in() || idents.llm_enabled())
        && (!matches!(code, FunctionCode::VARI | FunctionCode::VARS) || idents.scoped_var_instructions())
    {
        let raw_arg = match sep {
            '\0' | '\n' => "",
            ' ' | '\t' | '　' => &rest[sep.len_utf8()..],
            ';' => rest,
            _ => {
                return BorrowedParsedLine::Invalid {
                    raw,
                    message: format!("命令{cmd}の後の文字\"{sep}\"が解釈できません"),
                };
            }
        };
        return BorrowedParsedLine::Instruction { code, raw_arg };
    }

    let code = if idents.get_builtin_method(cmd).is_some()
        && matches!(sep, '(' | ' ' | '\t' | '\0' | '\n' | ';' | '　')
    {
        FunctionCode::Method
    } else {
        FunctionCode::Set
    };
    BorrowedParsedLine::Instruction {
        code,
        raw_arg: line,
    }
}

#[cfg(test)]
#[test]
fn parse_line_preserves_prefix_separators_and_full_space_fallback() {
    let config = emuera_core::Config { system_allow_full_space: false, ..Default::default() };
    let idents = IdentifierDictionary::new(&config, &emuera_data::ConstantData::new());
    let mut diag = DiagnosticSink::new(0, false);
    let pos = ScriptPosition::new("sample.erb", 3);
    for (raw, expected_code, expected_arg) in [
        ("print;comment", FunctionCode::PRINT, ";comment"),
        ("++A", FunctionCode::Set, "++A"),
        ("--A", FunctionCode::Set, "--A"),
        ("PRINT　A", FunctionCode::Set, "PRINT　A"),
        (" 　PRINT A", FunctionCode::Set, "　PRINT A"),
    ] {
        assert!(matches!(
            parse_line(raw, &config, &idents, &mut diag, Some(&pos), false),
            ParsedLine::Instruction { code, raw_arg } if code == expected_code && raw_arg == expected_arg
        ));
    }
    assert!(matches!(parse_line(";!; ;^; PRINT A", &config, &idents, &mut diag, None, false), ParsedLine::Null));
    assert_eq!(diag.warnings().len(), 1);
    assert_eq!(diag.warnings()[0].position.as_ref(), Some(&pos));
    assert_eq!(diag.warnings()[0].message,
        "行頭に予期しない全角スペースを発見しました(SystemAllowFullSpaceオプションで許可できます)");
}
