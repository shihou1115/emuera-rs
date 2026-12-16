use crate::ast::Expr;
use crate::eval::{eval_int, eval_str, eval_str_form};
use crate::methods::id::BuiltinMethodId;
use crate::methods::{check_fixed_types, check_min_max, optional_arg, require_arg};
use crate::parser::{ParseContext, parse_str_form_str};
use crate::value::{EvalContext, Value, ValueType};
use crate::var_eval;
use emuera_core::{
    EmueraError, LexicalAnalyzer, StringStream, WarningLevel, strlen_lang, substring_lang,
    to_full_width, to_half_width, utf_index_from_lang,
};
use crate::regex_util;
use std::borrow::Cow;

pub fn check_args(
    id: BuiltinMethodId,
    name: &str,
    args: &[Option<Expr>],
) -> Result<(), EmueraError> {
    match id {
        BuiltinMethodId::StrLenS
        | BuiltinMethodId::StrLenSU
        | BuiltinMethodId::ToInt
        | BuiltinMethodId::ToUpper
        | BuiltinMethodId::ToLower
        | BuiltinMethodId::ToHalf
        | BuiltinMethodId::ToFull
        | BuiltinMethodId::IsNumeric
        | BuiltinMethodId::Escape
        | BuiltinMethodId::StrForm
        | BuiltinMethodId::HtmlToPlainText
        | BuiltinMethodId::HtmlEscape => check_fixed_types(name, args, &[ValueType::Str]),

        BuiltinMethodId::Unicode => check_fixed_types(name, args, &[ValueType::Int]),
        BuiltinMethodId::UnicodeByte => check_fixed_types(name, args, &[ValueType::Str]),
        BuiltinMethodId::Convert => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::BarStr => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::StrCount => check_fixed_types(name, args, &[ValueType::Str, ValueType::Str]),
        // Emuera-EM: REPLACE(str, pattern, replacement[, mode]); with mode 1 the third argument
        // is a string array variable (checked when run, as in Emuera's ReplaceMethod).
        BuiltinMethodId::Replace => {
            check_min_max(name, args, 3, 4)?;
            require_arg(name, args, 0, ValueType::Str)?;
            require_arg(name, args, 1, ValueType::Str)?;
            require_arg(name, args, 2, ValueType::Str)?;
            optional_arg(name, args, 3, ValueType::Int)
        }

        BuiltinMethodId::SubString | BuiltinMethodId::SubStringU => {
            check_min_max(name, args, 1, 3)?;
            require_arg(name, args, 0, ValueType::Str)?;
            optional_arg(name, args, 1, ValueType::Int)?;
            optional_arg(name, args, 2, ValueType::Int)
        }
        BuiltinMethodId::StrFind | BuiltinMethodId::StrFindU => {
            check_min_max(name, args, 2, 3)?;
            require_arg(name, args, 0, ValueType::Str)?;
            require_arg(name, args, 1, ValueType::Str)?;
            optional_arg(name, args, 2, ValueType::Int)
        }
        BuiltinMethodId::ToStr | BuiltinMethodId::MoneyStr => {
            check_min_max(name, args, 1, 2)?;
            require_arg(name, args, 0, ValueType::Int)?;
            optional_arg(name, args, 1, ValueType::Str)
        }
        BuiltinMethodId::HashXxh32 => check_fixed_types(name, args, &[ValueType::Str]),
        BuiltinMethodId::EncodeToUni | BuiltinMethodId::CharAtU => {
            check_min_max(name, args, 1, 2)?;
            require_arg(name, args, 0, ValueType::Str)?;
            optional_arg(name, args, 1, ValueType::Int)
        }
        BuiltinMethodId::StrJoin => {
            check_min_max(name, args, 1, 4)?;
            let Some(Some(Expr::Var(v))) = args.first() else {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が変数ではありません"
                )));
            };
            if v.is_calc {
                return Err(EmueraError::code(format!(
                    "{name}関数に擬似変数{}は使用できません",
                    v.name()
                )));
            }
            if v.dimensions == 0 {
                return Err(EmueraError::code(format!(
                    "{name}関数の1番目の引数が配列変数ではありません"
                )));
            }
            optional_arg(name, args, 1, ValueType::Str)?;
            optional_arg(name, args, 2, ValueType::Int)?;
            optional_arg(name, args, 3, ValueType::Int)
        }
        _ => Err(EmueraError::exe(format!(
            "string::check_args called with non-string method {name}"
        ))),
    }
}

pub fn eval(
    id: BuiltinMethodId,
    args: &[Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<Value, EmueraError> {
    match id {
        BuiltinMethodId::StrLenS => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Int(strlen_lang(&s, ctx.config.use_language) as i64))
        }
        BuiltinMethodId::StrLenSU => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Int(s.encode_utf16().count() as i64))
        }
        BuiltinMethodId::SubString => {
            let s = eval_str_arg(args, 0, ctx)?;
            let start = opt_int(args, 1, ctx)?.unwrap_or(0);
            let len = opt_int(args, 2, ctx)?.unwrap_or(-1);
            Ok(Value::Str(substring_lang(
                &s,
                start,
                len,
                ctx.config.use_language,
            )))
        }
        BuiltinMethodId::SubStringU => {
            let s = eval_str_arg(args, 0, ctx)?;
            let start = opt_int(args, 1, ctx)?.unwrap_or(0);
            let len = opt_int(args, 2, ctx)?.unwrap_or(-1);
            Ok(Value::Str(substring_utf16(&s, start, len)))
        }
        BuiltinMethodId::StrFind => {
            let hay = eval_str_arg(args, 0, ctx)?;
            let needle = eval_str_arg(args, 1, ctx)?;
            // C# StrfindMethod: LangManager.GetUFTIndex maps a negative start to 0.
            let start = opt_int(args, 2, ctx)?.unwrap_or(0).max(0);
            let total_cols = strlen_lang(&hay, ctx.config.use_language) as i64;
            if start > total_cols {
                return Ok(Value::Int(-1));
            }
            let utf_start = utf_index_from_lang(&hay, start, ctx.config.use_language);
            // C# StrfindMethod: `UFTstart >= target.Length` returns -1 even for an empty word.
            if utf_start >= hay.chars().count() {
                return Ok(Value::Int(-1));
            }
            let byte_offset = hay
                .char_indices()
                .nth(utf_start)
                .map(|(b, _)| b)
                .unwrap_or(hay.len());
            if needle.is_empty() {
                return Ok(Value::Int(strlen_lang(
                    &hay[..byte_offset],
                    ctx.config.use_language,
                ) as i64));
            }
            match hay[byte_offset..].find(&needle) {
                Some(rel) => Ok(Value::Int(strlen_lang(
                    &hay[..byte_offset + rel],
                    ctx.config.use_language,
                ) as i64)),
                None => Ok(Value::Int(-1)),
            }
        }
        BuiltinMethodId::StrFindU => {
            let hay = eval_str_arg(args, 0, ctx)?;
            let needle = eval_str_arg(args, 1, ctx)?;
            let start = opt_int(args, 2, ctx)?.unwrap_or(0);
            // C# StrfindMethod: a start outside the string returns -1 (no error).
            if start < 0 {
                return Ok(Value::Int(-1));
            }
            Ok(Value::Int(strfind_utf16(&hay, &needle, start as usize)))
        }
        BuiltinMethodId::StrCount => {
            // C# StrCountMethod builds the Regex from argument 1 before reading argument 0.
            let pattern = eval_str_arg(args, 1, ctx)?;
            let re = regex_util::compile_with(&pattern, |detail, _| {
                format!("第2引数が正規表現として不正です：{detail}")
            })?;
            let target = eval_str_arg(args, 0, ctx)?;
            let mut count = 0i64;
            for m in re.find_iter(&target) {
                m.map_err(|e| regex_util::runtime_err("", e))?;
                count += 1;
            }
            Ok(Value::Int(count))
        }
        BuiltinMethodId::ToStr => {
            let val = eval_int_arg(args, 0, ctx)?;
            if let Some(fmt) = opt_str(args, 1, ctx)? {
                Ok(Value::Str(format_int_dotnet(val, &fmt).map_err(|_| {
                    EmueraError::code("TOSTR関数の書式指定が間違っています")
                })?))
            } else {
                Ok(Value::Str(val.to_string()))
            }
        }
        BuiltinMethodId::ToInt => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Int(to_int_emuera(&s, ctx.config.use_language)?))
        }
        BuiltinMethodId::ToUpper => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Str(s.to_uppercase()))
        }
        BuiltinMethodId::ToLower => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Str(s.to_lowercase()))
        }
        BuiltinMethodId::ToHalf => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Str(to_half_width(&s)))
        }
        BuiltinMethodId::ToFull => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Str(to_full_width(&s)))
        }
        // Emuera-EM's ReplaceMethod: mode 0 / omitted / >2 a regex replacement, 1 each match
        // replaced by the next element of a string array (from element 0; "" once used up),
        // 2 a plain text replacement without regex.
        BuiltinMethodId::Replace => {
            let target = eval_str_arg(args, 0, ctx)?;
            let pattern = eval_str_arg(args, 1, ctx)?;
            let mode = opt_int(args, 3, ctx)?.unwrap_or(0);
            if mode == 2 {
                let replacement = eval_str_arg(args, 2, ctx)?;
                return Ok(Value::Str(if pattern.is_empty() { target } else { target.replace(&pattern, &replacement) }));
            }
            // C# ReplaceMethod uses a fullwidth "２".
            let re = regex_util::compile_with(&pattern, |detail, _| {
                format!("第２引数が正規表現として不正です：{detail}")
            })?;
            if mode == 1 {
                let not_array = || EmueraError::code("REPLACE関数: 第3引数は文字列型1次元配列変数ではありません".to_owned());
                let Some(Some(Expr::Var(v))) = args.get(2) else { return Err(not_array()) };
                if v.is_calc || v.is_chara || v.dimensions != 1 || v.value_type != ValueType::Str {
                    return Err(not_array());
                }
                let len = var_eval::var_last_length(v, ctx)? as i64;
                let items = (0..len).map(|i| var_eval::get_var_str_at(v, &[i], ctx)).collect::<Result<Vec<_>, _>>()?;
                let mut next = items.into_iter();
                let replaced = re
                    .try_replacen(&target, 0, |_: &fancy_regex::Captures<'_, str>| next.next().unwrap_or_default())
                    .map_err(|e| regex_util::runtime_err("", e))?;
                return Ok(Value::Str(replaced.into_owned()));
            }
            let replacement = eval_str_arg(args, 2, ctx)?;
            let rust_rep = adapt_dotnet_replacement(&replacement);
            let replaced = re
                .try_replacen(&target, 0, rust_rep.as_ref())
                .map_err(|e| regex_util::runtime_err("", e))?;
            Ok(Value::Str(replaced.into_owned()))
        }
        BuiltinMethodId::Unicode => {
            let code = eval_int_arg(args, 0, ctx)?;
            if !(0..=0xFFFF).contains(&code) {
                return Err(EmueraError::code(format!(
                    "UNICODE関数に範囲外の値({code})が渡されました"
                )));
            }
            let u = code as u32;
            // C# Creator.Method.cs:2492-2501: reject control chars (`< 0x001F` except `\n`/`\r`,
            // plus `0x007F..=0x009F`) with a system line at runtime or a level-1 load warning.
            if (u < 0x001F && u != 0x000A && u != 0x000D) || (0x007F..=0x009F).contains(&u) {
                let notice = if let Some(pos) = ctx.position {
                    format!(
                        "注意:{}の{}行目でUNICODE関数に制御文字に対応する値(0x{u:X})が渡されました",
                        pos.filename, pos.line_no
                    )
                } else {
                    format!("注意:UNICODE関数に制御文字に対応する値(0x{u:X})が渡されました")
                };
                if !ctx.console.emit_system_line(&notice) {
                    ctx.diag.warn(
                        format!("UNICODE関数に制御文字に対応する値(0x{u:X})が渡されました"),
                        ctx.position.map(emuera_core::PositionRef::to_owned),
                        WarningLevel::Warn,
                    );
                }
                return Ok(Value::Str(String::new()));
            }
            let Some(ch) = char::from_u32(u) else {
                return Err(EmueraError::code(format!(
                    "UNICODE関数に無効なコードポイント(0x{u:04X})が渡されました"
                )));
            };
            Ok(Value::Str(ch.to_string()))
        }
        BuiltinMethodId::UnicodeByte => {
            let s = eval_str_arg(args, 0, ctx)?;
            let cp = s.chars().next().map(|c| c as u32 as i64).unwrap_or(0);
            Ok(Value::Int(cp))
        }
        BuiltinMethodId::Convert => {
            // C# ConvertMethod reads and checks the radix before the value.
            let radix = eval_int_arg(args, 1, ctx)?;
            if !matches!(radix, 2 | 8 | 10 | 16) {
                return Err(EmueraError::code(
                    "CONVERT関数の第２引数は2, 8, 10, 16のいずれかでなければなりません",
                ));
            }
            let val = eval_int_arg(args, 0, ctx)?;
            let u = val as u64;
            let out = match radix {
                2 => format!("{u:b}"),
                8 => format!("{u:o}"),
                16 => format!("{u:x}"),
                _ => val.to_string(),
            };
            Ok(Value::Str(out))
        }
        BuiltinMethodId::IsNumeric => {
            let s = eval_str_arg(args, 0, ctx)?;
            if s.is_empty()
                || s.encode_utf16().count() < strlen_lang(&s, ctx.config.use_language)
            {
                return Ok(Value::Int(0));
            }
            // Mirrors C# IsNumericMethod: sign pre-check, NumericCheck (which may
            // throw), then an optional '.' followed only by digits ("1." is numeric).
            let mut st = StringStream::new(&s);
            let c = st.current();
            if !c.is_ascii_digit() && c != '+' && c != '-' {
                return Ok(Value::Int(0));
            }
            if (c == '+' || c == '-') && !st.next().is_ascii_digit() {
                return Ok(Value::Int(0));
            }
            if !LexicalAnalyzer::numeric_check(&mut st)? {
                return Ok(Value::Int(0));
            }
            if !st.eos() {
                if st.current() != '.' {
                    return Ok(Value::Int(0));
                }
                st.shift_next();
                while !st.eos() {
                    if !st.current().is_ascii_digit() {
                        return Ok(Value::Int(0));
                    }
                    st.shift_next();
                }
            }
            Ok(Value::Int(1))
        }
        BuiltinMethodId::Escape => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Str(regex_escape_dotnet(&s)))
        }
        BuiltinMethodId::HashXxh32 => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Int(i64::from(xxh32(s.as_bytes(), 0))))
        }
        BuiltinMethodId::EncodeToUni => {
            // C# EncodeToUniMethod (with its "ENCOIDETOUNI" typo): an empty string returns -1
            // before the position is read; bad positions throw; a surrogate pair gives the code
            // point (char.ConvertToUtf32).
            let s = eval_str_arg(args, 0, ctx)?;
            if s.is_empty() {
                return Ok(Value::Int(-1));
            }
            let pos = opt_int(args, 1, ctx)?.unwrap_or(0);
            if pos < 0 {
                return Err(EmueraError::code(format!("ENCOIDETOUNI関数の第２引数({pos})が負の値です")));
            }
            let units: Vec<u16> = s.encode_utf16().collect();
            if pos as usize >= units.len() {
                return Err(EmueraError::code(format!(
                    "ENCOIDETOUNI関数の第２引数({pos})が第１引数の文字列({s})の文字数を超えています"
                )));
            }
            let unit = units[pos as usize];
            let next = units.get(pos as usize + 1).copied();
            match (unit, next) {
                (0xD800..=0xDBFF, Some(low @ 0xDC00..=0xDFFF)) => Ok(Value::Int(
                    0x10000 + ((i64::from(unit) - 0xD800) << 10) + (i64::from(low) - 0xDC00),
                )),
                (0xD800..=0xDFFF, _) => Err(EmueraError::code(format!(
                    "インデックス {pos} に有効なサロゲート ペアがありません。"
                ))),
                _ => Ok(Value::Int(i64::from(unit))),
            }
        }
        BuiltinMethodId::CharAtU => {
            let s = eval_str_arg(args, 0, ctx)?;
            let pos = opt_int(args, 1, ctx)?.unwrap_or(0);
            if pos < 0 {
                return Ok(Value::Str(String::new()));
            }
            match s.encode_utf16().nth(pos as usize) {
                Some(u) => Ok(Value::Str(String::from_utf16_lossy(&[u]))),
                None => Ok(Value::Str(String::new())),
            }
        }
        BuiltinMethodId::StrForm => {
            let template = eval_str_arg(args, 0, ctx)?;
            let sf = {
                let mut pctx = ParseContext {
                    config: ctx.config,
                    constant: ctx.constant,
                    idents: ctx.idents,
                    diag: ctx.diag,
                    allow_private_vars: ctx.private_var_defs,
                    position: ctx.position.map(emuera_core::PositionRef::to_owned),
                };
                parse_str_form_str(&template, &mut pctx)
            };
            // C# StrFormMethod wraps every expansion error with the template text.
            // The position of the failing line (possibly inside a called function) is kept.
            let wrap = |e: EmueraError| match e {
                EmueraError::Code { message, position }
                | EmueraError::IdentifierNotFound { message, position, .. } => EmueraError::Code {
                    message: format!("STRFORM関数:文字列\"{template}\"の展開エラー:{message}"),
                    position,
                },
                EmueraError::Exe { position, .. } | EmueraError::NotImpl { position, .. } => EmueraError::Code {
                    message: format!("STRFORM関数:文字列\"{template}\"の展開処理中にエラーが発生しました"),
                    position,
                },
                _ => EmueraError::code(format!("STRFORM関数:文字列\"{template}\"の展開処理中にエラーが発生しました")),
            };
            let sf = sf.map_err(wrap)?;
            Ok(Value::Str(eval_str_form(&sf, ctx).map_err(wrap)?))
        }
        BuiltinMethodId::StrJoin => {
            let Some(Some(Expr::Var(vref))) = args.first() else {
                return Err(EmueraError::exe("STRJOINの変数引数が不正です"));
            };
            // C# StrJoinMethod: delimiter, start, count, the variable's indices, then the
            // negative-count check and IsArrayRangeValid(start, start + count, 2, 3).
            let delimiter = opt_str(args, 1, ctx)?.unwrap_or_else(|| ",".to_string());
            let start = opt_int(args, 2, ctx)?.unwrap_or(0);
            let count = match opt_int(args, 3, ctx)? {
                Some(c) => c,
                None => (var_eval::var_last_length(vref, ctx)? as i64).wrapping_sub(start),
            };
            let prefix = crate::methods::math::eval_prefix_checked(vref, ctx)?;
            if count < 0 {
                return Err(EmueraError::code(format!(
                    "STRJOINの第4引数({count})が負の値になっています"
                )));
            }
            let end = start.saturating_add(count);
            var_eval::check_array_range(vref, &prefix, start, end, "STRJOIN", 2, 3, ctx)?;
            let joined = var_eval::get_joined_str(vref, &prefix, &delimiter, start, count, ctx)?;
            Ok(Value::Str(joined))
        }
        BuiltinMethodId::BarStr => {
            let val = eval_int_arg(args, 0, ctx)?;
            let max = eval_int_arg(args, 1, ctx)?;
            let len = eval_int_arg(args, 2, ctx)?;
            if max <= 0 {
                return Err(EmueraError::code("BARの最大値が正の値ではありません"));
            }
            if len <= 0 {
                return Err(EmueraError::code("BARの長さが正の値ではありません"));
            }
            let len_u = len as usize;
            let filled = bar_filled_count(val, max, len);
            let empty = len_u.saturating_sub(filled);
            let mut bar = String::with_capacity(len_u + 2);
            bar.push('[');
            for _ in 0..filled {
                bar.push(ctx.replace.bar_char1);
            }
            for _ in 0..empty {
                bar.push(ctx.replace.bar_char2);
            }
            bar.push(']');
            Ok(Value::Str(bar))
        }
        BuiltinMethodId::MoneyStr => {
            let money = eval_int_arg(args, 0, ctx)?;
            let num_str = if let Some(fmt) = opt_str(args, 1, ctx)? {
                format_int_dotnet(money, &fmt).map_err(|_| {
                    EmueraError::code("MONEYSTR関数の第2引数の書式指定が間違っています")
                })?
            } else {
                money.to_string()
            };
            let out = if ctx.replace.money_first {
                format!("{}{num_str}", ctx.replace.money_label)
            } else {
                format!("{num_str}{}", ctx.replace.money_label)
            };
            Ok(Value::Str(out))
        }
        BuiltinMethodId::HtmlEscape => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Str(html_escape(&s)))
        }
        BuiltinMethodId::HtmlToPlainText => {
            let s = eval_str_arg(args, 0, ctx)?;
            Ok(Value::Str(emuera_core::html_text::html_to_plain_text(&s)?))
        }
        _ => Err(EmueraError::exe("string::eval called with non-string method")),
    }
}

fn eval_int_arg(
    args: &[Option<Expr>],
    idx: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<i64, EmueraError> {
    eval_int(args[idx].as_ref().unwrap(), ctx)
}

fn eval_str_arg(
    args: &[Option<Expr>],
    idx: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<String, EmueraError> {
    eval_str(args[idx].as_ref().unwrap(), ctx)
}

fn opt_int(
    args: &[Option<Expr>],
    idx: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<Option<i64>, EmueraError> {
    match args.get(idx).and_then(|a| a.as_ref()) {
        Some(e) => Ok(Some(eval_int(e, ctx)?)),
        None => Ok(None),
    }
}

fn opt_str(
    args: &[Option<Expr>],
    idx: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<Option<String>, EmueraError> {
    match args.get(idx).and_then(|a| a.as_ref()) {
        Some(e) => Ok(Some(eval_str(e, ctx)?)),
        None => Ok(None),
    }
}

fn substring_utf16(s: &str, start: i64, len: i64) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    if start >= units.len() as i64 || len == 0 {
        return String::new();
    }
    let start_u = start.max(0) as usize;
    let end_u = if len < 0 {
        units.len()
    } else {
        start_u.saturating_add(len as usize).min(units.len())
    };
    String::from_utf16_lossy(&units[start_u..end_u])
}

fn strfind_utf16(hay: &str, needle: &str, start_u16: usize) -> i64 {
    let hay_units: Vec<u16> = hay.encode_utf16().collect();
    // C# StrfindMethod: `UFTstart >= target.Length` returns -1 even for an empty word.
    if start_u16 >= hay_units.len() {
        return -1;
    }
    if needle.is_empty() {
        return start_u16 as i64;
    }
    let needle_units: Vec<u16> = needle.encode_utf16().collect();
    if start_u16 + needle_units.len() > hay_units.len() {
        return -1;
    }
    for pos in start_u16..=hay_units.len() - needle_units.len() {
        if hay_units[pos..pos + needle_units.len()] == needle_units[..] {
            return pos as i64;
        }
    }
    -1
}

fn adapt_dotnet_replacement(rep: &str) -> Cow<'_, str> {
    if !rep.contains('$') {
        return Cow::Borrowed(rep);
    }
    let mut out = String::with_capacity(rep.len());
    let mut chars = rep.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '$' {
            match chars.peek().copied() {
                Some('$') => {
                    chars.next();
                    out.push_str("$$");
                }
                Some('&') => {
                    chars.next();
                    out.push_str("${0}");
                }
                // .NET `$1X` is group 1 then "X"; the regex crate would read a group named "1X".
                Some(d) if d.is_ascii_digit() => {
                    out.push_str("${");
                    while let Some(d) = chars.peek().copied().filter(char::is_ascii_digit) {
                        out.push(d);
                        chars.next();
                    }
                    out.push('}');
                }
                Some('{') => out.push('$'),
                // Any other `$` is literal in .NET.
                _ => out.push_str("$$"),
            }
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

fn regex_escape_dotnet(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' | '*' | '+' | '?' | '|' | '{' | '[' | '(' | ')' | '^' | '$' | '.' | '#' | ' ' => {
                out.push('\\');
                out.push(c);
            }
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

pub(crate) fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// Plain text a `HTML_PRINT` of `s` would show (tags removed, entities decoded).
pub(crate) fn html_plain_text(s: &str) -> String {
    html_to_plain_text(s)
}

fn html_to_plain_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        if c == '<' {
            let tag_start = idx + 1;
            let mut quote: Option<char> = None;
            let mut tag_end = None;
            for (j, tc) in chars.by_ref() {
                if let Some(q) = quote {
                    if tc == q {
                        quote = None;
                    }
                } else if tc == '\'' || tc == '"' {
                    quote = Some(tc);
                } else if tc == '>' {
                    tag_end = Some(j);
                    break;
                }
            }
            if let Some(end) = tag_end {
                let inner = s[tag_start..end].trim();
                let name = inner
                    .trim_start_matches('/')
                    .split(|ch: char| ch.is_whitespace() || ch == '/')
                    .next()
                    .unwrap_or("");
                if name.eq_ignore_ascii_case("br") {
                    out.push('\n');
                }
            } else {
                out.push('<');
                out.push_str(&s[tag_start..]);
                break;
            }
        } else if c == '&' {
            let rest = &s[idx..];
            if let Some(semi) = rest.find(';') {
                let entity = &rest[1..semi];
                if let Some(decoded) = decode_html_entity(entity) {
                    out.push(decoded);
                    for _ in 0..semi {
                        chars.next();
                    }
                    continue;
                }
            }
            out.push('&');
        } else {
            out.push(c);
        }
    }
    out
}

fn decode_html_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{00A0}'),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            u32::from_str_radix(&entity[2..], 16)
                .ok()
                .and_then(char::from_u32)
        }
        _ if entity.starts_with('#') => entity[1..].parse::<u32>().ok().and_then(char::from_u32),
        _ => None,
    }
}

pub(crate) fn format_int_dotnet(val: i64, fmt: &str) -> Result<String, EmueraError> {
    if fmt.is_empty() {
        return Ok(val.to_string());
    }
    // Standard single-letter + optional precision format specifiers (e.g. D4, X8, N0, F2, G)
    let first = fmt.as_bytes()[0] as char;
    let rest = &fmt[first.len_utf8()..];
    if first.is_ascii_alphabetic()
        && (rest.is_empty() || (rest.len() <= 2 && rest.chars().all(|c| c.is_ascii_digit())))
    {
        let prec: Option<usize> = if rest.is_empty() {
            None
        } else {
            Some(
                rest.parse::<usize>()
                    .map_err(|_| EmueraError::code(format!("不正な書式指定子です: {fmt}")))?,
            )
        };
        let abs_u = val.unsigned_abs();
        let sign = if val < 0 { "-" } else { "" };
        return match first {
            'd' | 'D' => {
                let width = prec.unwrap_or(1);
                Ok(format!("{sign}{abs_u:0width$}"))
            }
            'x' => {
                let width = prec.unwrap_or(1);
                Ok(format!("{:0width$x}", val as u64))
            }
            'X' => {
                let width = prec.unwrap_or(1);
                Ok(format!("{:0width$X}", val as u64))
            }
            'g' | 'G' => Ok(val.to_string()),
            'f' | 'F' => {
                let p = prec.unwrap_or(2);
                if p == 0 {
                    Ok(val.to_string())
                } else {
                    Ok(format!("{val}.{}", "0".repeat(p)))
                }
            }
            'n' | 'N' => {
                let p = prec.unwrap_or(2);
                let grouped = group_digits(&abs_u.to_string());
                if p == 0 {
                    Ok(format!("{sign}{grouped}"))
                } else {
                    Ok(format!("{sign}{grouped}.{}", "0".repeat(p)))
                }
            }
            'e' | 'E' => {
                let p = prec.unwrap_or(6);
                let f = val as f64;
                if first == 'e' {
                    Ok(format!("{f:.p$e}"))
                } else {
                    Ok(format!("{f:.p$E}"))
                }
            }
            'p' | 'P' => {
                let p = prec.unwrap_or(2);
                let pct = val.saturating_mul(100);
                let grouped = group_digits(&pct.unsigned_abs().to_string());
                let psign = if pct < 0 { "-" } else { "" };
                if p == 0 {
                    Ok(format!("{psign}{grouped} %"))
                } else {
                    Ok(format!("{psign}{grouped}.{} %", "0".repeat(p)))
                }
            }
            'c' | 'C' => {
                let p = prec.unwrap_or(0);
                let grouped = group_digits(&abs_u.to_string());
                if p == 0 {
                    Ok(format!("{sign}{grouped}"))
                } else {
                    Ok(format!("{sign}{grouped}.{}", "0".repeat(p)))
                }
            }
            _ => Err(EmueraError::code(format!("不正な標準数値書式文字列です: {fmt}"))),
        };
    }

    Ok(format_custom_dotnet(val, fmt))
}

fn group_digits(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

fn split_format_sections(fmt: &str) -> Vec<&str> {
    let mut sections = Vec::new();
    let mut start = 0;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (idx, c) in fmt.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        if c == '\\' {
            escaped = true;
        } else if c == '\'' || c == '"' {
            quote = Some(c);
        } else if c == ';' {
            sections.push(&fmt[start..idx]);
            start = idx + 1;
            if sections.len() == 2 {
                break;
            }
        }
    }
    sections.push(&fmt[start..]);
    sections
}

#[derive(Clone)]
enum FmtTok {
    DigitZero,
    DigitSharp,
    Comma,
    Literal(char),
}

fn format_custom_dotnet(val: i64, fmt: &str) -> String {
    let sections = split_format_sections(fmt);
    let (section, emit_minus) = match sections.len() {
        1 => (sections[0], val < 0),
        2 => {
            if val < 0 {
                (sections[1], false)
            } else {
                (sections[0], false)
            }
        }
        _ => {
            if val > 0 {
                (sections[0], false)
            } else if val < 0 {
                (sections[1], false)
            } else {
                (sections[2], false)
            }
        }
    };
    if section.is_empty() && sections.len() > 1 {
        return String::new();
    }

    let mut scale_div = 1i128;
    let mut scale_mul = 1i128;
    let mut int_tokens: Vec<FmtTok> = Vec::new();
    let mut frac_tokens: Vec<FmtTok> = Vec::new();
    let mut in_frac = false;
    let mut seen_dot = false;
    let mut chars = section.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next_c) = chars.next() {
                    let t = FmtTok::Literal(next_c);
                    if in_frac {
                        frac_tokens.push(t);
                    } else {
                        int_tokens.push(t);
                    }
                }
            }
            '\'' | '"' => {
                for qc in chars.by_ref() {
                    if qc == c {
                        break;
                    }
                    let t = FmtTok::Literal(qc);
                    if in_frac {
                        frac_tokens.push(t);
                    } else {
                        int_tokens.push(t);
                    }
                }
            }
            '.' if !seen_dot => {
                seen_dot = true;
                in_frac = true;
            }
            '0' => {
                if in_frac {
                    frac_tokens.push(FmtTok::DigitZero);
                } else {
                    int_tokens.push(FmtTok::DigitZero);
                }
            }
            '#' => {
                if in_frac {
                    frac_tokens.push(FmtTok::DigitSharp);
                } else {
                    int_tokens.push(FmtTok::DigitSharp);
                }
            }
            ',' if !in_frac => int_tokens.push(FmtTok::Comma),
            '%' => {
                scale_mul = scale_mul.saturating_mul(100);
                let t = FmtTok::Literal('%');
                if in_frac {
                    frac_tokens.push(t);
                } else {
                    int_tokens.push(t);
                }
            }
            '‰' => {
                scale_mul = scale_mul.saturating_mul(1000);
                let t = FmtTok::Literal('‰');
                if in_frac {
                    frac_tokens.push(t);
                } else {
                    int_tokens.push(t);
                }
            }
            _ => {
                let t = FmtTok::Literal(c);
                if in_frac {
                    frac_tokens.push(t);
                } else {
                    int_tokens.push(t);
                }
            }
        }
    }

    // Trailing commas immediately after the last integer digit placeholder divide by 1000 each
    let last_digit_idx = int_tokens
        .iter()
        .rposition(|t| matches!(t, FmtTok::DigitZero | FmtTok::DigitSharp));
    let mut use_grouping = false;
    if let Some(last_d) = last_digit_idx {
        let mut i = int_tokens.len();
        while i > 0 {
            i -= 1;
            if matches!(int_tokens[i], FmtTok::Comma) {
                if i > last_d {
                    scale_div = scale_div.saturating_mul(1000);
                    int_tokens.remove(i);
                } else if int_tokens[..i]
                    .iter()
                    .any(|t| matches!(t, FmtTok::DigitZero | FmtTok::DigitSharp))
                {
                    use_grouping = true;
                    int_tokens.remove(i);
                }
            }
        }
    }

    let scaled = ((val.unsigned_abs() as i128).saturating_mul(scale_mul)) / scale_div;
    let total_int_slots = int_tokens
        .iter()
        .filter(|t| matches!(t, FmtTok::DigitZero | FmtTok::DigitSharp))
        .count();
    let has_any_digit_slot = total_int_slots > 0
        || frac_tokens
            .iter()
            .any(|t| matches!(t, FmtTok::DigitZero | FmtTok::DigitSharp));

    let digit_chars: Vec<char> = if scaled == 0
        && !int_tokens.iter().any(|t| matches!(t, FmtTok::DigitZero))
    {
        Vec::new()
    } else {
        scaled.to_string().chars().collect()
    };

    let mut out = String::new();
    if emit_minus {
        out.push('-');
    }

    if !has_any_digit_slot {
        for t in &int_tokens {
            if let FmtTok::Literal(ch) = t {
                out.push(*ch);
            }
        }
        return out;
    }

    // Overflow prefix when digits exceed slot count
    let extra_digits = digit_chars.len().saturating_sub(total_int_slots);
    let mut int_rev_buf: Vec<char> = Vec::new();
    let mut group_counter = 0usize;
    let mut d_pos = digit_chars.len();
    let mut slot_remaining = total_int_slots;

    let push_grouped = |buf: &mut Vec<char>, ch: char, count: &mut usize| {
        if use_grouping && *count > 0 && (*count).is_multiple_of(3) {
            buf.push(',');
        }
        buf.push(ch);
        *count += 1;
    };

    for t in int_tokens.iter().rev() {
        match t {
            FmtTok::DigitZero => {
                let ch = if d_pos > extra_digits {
                    d_pos -= 1;
                    digit_chars[d_pos]
                } else {
                    '0'
                };
                push_grouped(&mut int_rev_buf, ch, &mut group_counter);
                slot_remaining -= 1;
                if slot_remaining == 0 && extra_digits > 0 {
                    for &ed in digit_chars[..extra_digits].iter().rev() {
                        push_grouped(&mut int_rev_buf, ed, &mut group_counter);
                    }
                }
            }
            FmtTok::DigitSharp => {
                if d_pos > extra_digits {
                    d_pos -= 1;
                    push_grouped(&mut int_rev_buf, digit_chars[d_pos], &mut group_counter);
                }
                slot_remaining -= 1;
                if slot_remaining == 0 && extra_digits > 0 {
                    for &ed in digit_chars[..extra_digits].iter().rev() {
                        push_grouped(&mut int_rev_buf, ed, &mut group_counter);
                    }
                }
            }
            FmtTok::Comma => {
                int_rev_buf.push(',');
            }
            FmtTok::Literal(ch) => {
                int_rev_buf.push(*ch);
            }
        }
    }
    for ch in int_rev_buf.into_iter().rev() {
        out.push(ch);
    }

    if seen_dot {
        let has_frac_zero = frac_tokens
            .iter()
            .any(|t| matches!(t, FmtTok::DigitZero));
        if has_frac_zero {
            out.push('.');
        }
        for t in &frac_tokens {
            match t {
                FmtTok::DigitZero => out.push('0'),
                FmtTok::DigitSharp => {}
                FmtTok::Literal(ch) => out.push(*ch),
                FmtTok::Comma => {}
            }
        }
    }

    out
}

/// xxHash32 (`System.IO.Hashing.XxHash32.HashToUInt32` と同じ結果)。
fn xxh32(input: &[u8], seed: u32) -> u32 {
    const P1: u32 = 0x9E37_79B1;
    const P2: u32 = 0x85EB_CA77;
    const P3: u32 = 0xC2B2_AE3D;
    const P4: u32 = 0x27D4_EB2F;
    const P5: u32 = 0x1656_67B1;
    let read = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let round = |acc: u32, lane: u32| acc.wrapping_add(lane.wrapping_mul(P2)).rotate_left(13).wrapping_mul(P1);
    let mut rest = input;
    let mut h = if input.len() >= 16 {
        let mut v = [
            seed.wrapping_add(P1).wrapping_add(P2),
            seed.wrapping_add(P2),
            seed,
            seed.wrapping_sub(P1),
        ];
        while rest.len() >= 16 {
            for (i, acc) in v.iter_mut().enumerate() {
                *acc = round(*acc, read(&rest[i * 4..]));
            }
            rest = &rest[16..];
        }
        v[0].rotate_left(1)
            .wrapping_add(v[1].rotate_left(7))
            .wrapping_add(v[2].rotate_left(12))
            .wrapping_add(v[3].rotate_left(18))
    } else {
        seed.wrapping_add(P5)
    };
    h = h.wrapping_add(input.len() as u32);
    while rest.len() >= 4 {
        h = h.wrapping_add(read(rest).wrapping_mul(P3)).rotate_left(17).wrapping_mul(P4);
        rest = &rest[4..];
    }
    for &b in rest {
        h = h.wrapping_add(u32::from(b).wrapping_mul(P5)).rotate_left(11).wrapping_mul(P1);
    }
    h ^= h >> 15;
    h = h.wrapping_mul(P2);
    h ^= h >> 13;
    h = h.wrapping_mul(P3);
    h ^ (h >> 16)
}

/// `TOINT` (`ToIntMethod`): the string is read like an integer literal, so `0x`/`0b` prefixes and
/// `e`/`p` exponents work (eraTW's colour tables are `"0x780000"` strings). Anything else (leading
/// spaces, full-width characters, trailing text) gives 0; a `.` followed only by digits truncates.
fn to_int_emuera(s: &str, lang: emuera_core::UseLanguage) -> Result<i64, EmueraError> {
    if s.is_empty() || s.encode_utf16().count() < strlen_lang(s, lang) {
        return Ok(0);
    }
    let mut st = StringStream::new(s);
    let first = st.current();
    let signed = matches!(first, '+' | '-');
    if !first.is_ascii_digit() && !signed {
        return Ok(0);
    }
    if signed && !st.next().is_ascii_digit() {
        return Ok(0);
    }
    let value = LexicalAnalyzer::read_int64(&mut st, true)?;
    if !st.eos() {
        if st.current() != '.' {
            return Ok(0);
        }
        st.shift_next();
        while !st.eos() {
            if !st.current().is_ascii_digit() {
                return Ok(0);
            }
            st.shift_next();
        }
    }
    Ok(value)
}

/// C# ExpressionMediator.CreateBar: `count = (int)(var * length / max)` in an unchecked
/// context (the product wraps and the cast keeps the low 32 bits), then clamped to 0..=length.
pub fn bar_filled_count(var: i64, max: i64, length: i64) -> usize {
    let count = i64::from((var.wrapping_mul(length) / max) as i32);
    count.clamp(0, length) as usize
}

#[cfg(test)]
mod xxh32_tests {
    use super::xxh32;

    #[test]
    fn matches_reference_vectors() {
        assert_eq!(xxh32(b"", 0), 0x02CC_5D05);
        assert_eq!(xxh32(b"a", 0), 0x550D_7456);
        assert_eq!(xxh32(b"abc", 0), 0x32D1_53FF);
        assert_eq!(xxh32(b"Nobody inspects the spammish repetition", 0), 0xE229_3B2F);
    }
}
