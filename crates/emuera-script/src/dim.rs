use crate::ast::Expr;
use crate::eval::{eval_expr, restructure};
use crate::parser::{ArgsEndWith, ParseContext, TermEndWith, parse_arguments, parse_integer_expression};
use crate::value::{EvalContext, Value};
use emuera_core::{EmueraError, OperatorCode, ScriptPosition, Word, WordCollection};
use emuera_data::{UserDefScope, UserDefinedVarDef};

/// Parses a `#DIM` or `#DIMS` variable declaration (`UserDefinedVariable.cs`).
pub fn parse_dim_line(
    wc: &mut WordCollection,
    dims: bool,
    is_private: bool,
    position: Option<ScriptPosition>,
    ctx: &mut EvalContext<'_>,
) -> Result<UserDefinedVarDef, EmueraError> {
    let dim_type = if dims { "#DIMS" } else { "#DIM" };
    let mut is_const = false;
    let mut is_ref = false;
    let mut is_static = true;
    let mut static_defined = false;
    let mut is_global = false;
    let mut is_savedata = false;
    let mut chara_data = false;
    let mut var_name: Option<String> = None;
    let mut last_keyword = dim_type.to_string();

    while let Word::Identifier(raw_kw) = wc.current_word().clone() {
        wc.shift_next();
        let kw = ctx.idents.norm_var(&raw_kw);
        last_keyword = kw.clone();
        match kw.as_str() {
            "CONST" => {
                if chara_data {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCHARADATAキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_global {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とGLOBALキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_savedata {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とSAVEDATAキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_ref {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とREFキーワードは同時に指定できません"),
                        position,
                    });
                }
                if !is_static {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とDYNAMICキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_const {
                    return Err(EmueraError::Code {
                        message: format!("{kw}キーワードが二重に指定されています"),
                        position,
                    });
                }
                is_const = true;
            }
            "REF" => {
                if static_defined && is_static {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とSTATICキーワードは同時に指定できません"),
                        position,
                    });
                }
                if chara_data {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCHARADATAキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_global {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とGLOBALキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_savedata {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とSAVEDATAキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_const {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCONSTキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_ref {
                    return Err(EmueraError::Code {
                        message: format!("{kw}キーワードが二重に指定されています"),
                        position,
                    });
                }
                is_ref = true;
                is_static = false;
            }
            "DYNAMIC" => {
                if !is_private {
                    return Err(EmueraError::Code {
                        message: format!("広域変数の宣言に{kw}キーワードは指定できません"),
                        position,
                    });
                }
                if chara_data {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCHARADATAキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_const {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCONSTキーワードは同時に指定できません"),
                        position,
                    });
                }
                if static_defined {
                    return Err(EmueraError::Code {
                        message: if is_static {
                            "STATICとDYNAMICキーワードは同時に指定できません".to_string()
                        } else {
                            format!("{kw}キーワードが二重に指定されています")
                        },
                        position,
                    });
                }
                static_defined = true;
                is_static = false;
            }
            "STATIC" => {
                if !is_private {
                    return Err(EmueraError::Code {
                        message: format!("広域変数の宣言に{kw}キーワードは指定できません"),
                        position,
                    });
                }
                if chara_data {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCHARADATAキーワードは同時に指定できません"),
                        position,
                    });
                }
                if static_defined {
                    return Err(EmueraError::Code {
                        message: if !is_static {
                            "STATICとDYNAMICキーワードは同時に指定できません".to_string()
                        } else {
                            format!("{kw}キーワードが二重に指定されています")
                        },
                        position,
                    });
                }
                if is_ref {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とREFキーワードは同時に指定できません"),
                        position,
                    });
                }
                static_defined = true;
                is_static = true;
            }
            "GLOBAL" => {
                if is_private {
                    return Err(EmueraError::Code {
                        message: format!("ローカル変数の宣言に{kw}キーワードは指定できません"),
                        position,
                    });
                }
                if chara_data {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCHARADATAキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_ref {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とREFキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_const {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCONSTキーワードは同時に指定できません"),
                        position,
                    });
                }
                if static_defined {
                    return Err(EmueraError::Code {
                        message: if is_static {
                            "STATICとGLOBALキーワードは同時に指定できません".to_string()
                        } else {
                            "DYNAMICとGLOBALキーワードは同時に指定できません".to_string()
                        },
                        position,
                    });
                }
                if is_global {
                    return Err(EmueraError::Code {
                        message: format!("{kw}キーワードが二重に指定されています"),
                        position,
                    });
                }
                is_global = true;
            }
            "SAVEDATA" => {
                if is_private {
                    return Err(EmueraError::Code {
                        message: format!("ローカル変数の宣言に{kw}キーワードは指定できません"),
                        position,
                    });
                }
                if static_defined {
                    return Err(EmueraError::Code {
                        message: if is_static {
                            "STATICとSAVEDATAキーワードは同時に指定できません".to_string()
                        } else {
                            "DYNAMICとSAVEDATAキーワードは同時に指定できません".to_string()
                        },
                        position,
                    });
                }
                if is_ref {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とREFキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_const {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCONSTキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_savedata {
                    return Err(EmueraError::Code {
                        message: format!("{kw}キーワードが二重に指定されています"),
                        position,
                    });
                }
                is_savedata = true;
            }
            "CHARADATA" => {
                if is_private {
                    return Err(EmueraError::Code {
                        message: format!("ローカル変数の宣言に{kw}キーワードは指定できません"),
                        position,
                    });
                }
                if is_ref {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とREFキーワードは同時に指定できません"),
                        position,
                    });
                }
                if is_const {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とCONSTキーワードは同時に指定できません"),
                        position,
                    });
                }
                if static_defined {
                    return Err(EmueraError::Code {
                        message: if is_static {
                            format!("{kw}とSTATICキーワードは同時に指定できません")
                        } else {
                            format!("{kw}とDYNAMICキーワードは同時に指定できません")
                        },
                        position,
                    });
                }
                if is_global {
                    return Err(EmueraError::Code {
                        message: format!("{kw}とGLOBALキーワードは同時に指定できません"),
                        position,
                    });
                }
                if chara_data {
                    return Err(EmueraError::Code {
                        message: format!("{kw}キーワードが二重に指定されています"),
                        position,
                    });
                }
                chara_data = true;
            }
            _ => {
                var_name = Some(kw);
                break;
            }
        }
    }

    let name = var_name.ok_or_else(|| EmueraError::Code {
        message: format!("{last_keyword}の後に有効な変数名が指定されていません"),
        position: position.clone(),
    })?;

    if !is_private {
        ctx.idents.check_user_var_name(&name)?;
    }

    let mut size_num: Vec<usize> = Vec::new();
    if wc.eol() {
        if is_const {
            return Err(EmueraError::code(
                "CONSTキーワードが指定されていますが初期値が設定されていません",
            ));
        }
        size_num.push(1);
    } else if wc.current_word().word_type() == ',' {
        while !wc.eol() {
            if wc.current_word().word_type() == '=' {
                break;
            }
            if wc.current_word().word_type() != ',' {
                return Err(EmueraError::Code {
                    message: "書式が間違っています".to_string(),
                    position,
                });
            }
            wc.shift_next();
            if is_ref {
                size_num.push(0);
                if wc.eol() {
                    break;
                }
                if wc.current_word().word_type() == ',' {
                    continue;
                }
            }
            if wc.eol() {
                return Err(EmueraError::code(
                    "カンマの後に有効な定数式が指定されていません",
                ));
            }
            let arg = {
                let mut pctx = ParseContext {
                    config: ctx.config,
                    constant: ctx.constant,
                    idents: ctx.idents,
                    diag: ctx.diag,
                    allow_private_vars: ctx.private_var_defs,
                    position: position.clone(),
                };
                parse_integer_expression(wc, TermEndWith::COMMA_ASSIGNMENT, &mut pctx)?
            };
            let folded = restructure(arg, ctx)?;
            let Expr::Int(sz) = folded else {
                return Err(EmueraError::code(
                    "カンマの後に有効な定数式が指定されていません",
                ));
            };
            if is_ref {
                if sz != 0 {
                    return Err(EmueraError::code(
                        "参照型変数にはサイズを指定できません(サイズを省略するか0を指定してください)",
                    ));
                }
                continue;
            }
            if !(1..=1_000_000).contains(&sz) {
                return Err(EmueraError::code(
                    "ユーザー定義変数のサイズは1以上1000000以下でなければなりません",
                ));
            }
            size_num.push(sz as usize);
        }
    }

    let mut default_int = Vec::new();
    let mut default_str = Vec::new();
    if wc.current_word().word_type() != '=' {
        if is_const {
            return Err(EmueraError::code(
                "CONSTキーワードが指定されていますが初期値が設定されていません",
            ));
        }
    } else {
        if !matches!(wc.current_word(), Word::Operator(OperatorCode::Assignment)) {
            return Err(EmueraError::code("予期しない演算子を発見しました"));
        }
        if is_ref {
            return Err(EmueraError::code("参照型変数には初期値を設定できません"));
        }
        if size_num.len() >= 2 {
            return Err(EmueraError::code("多次元変数には初期値を設定できません"));
        }
        if chara_data {
            return Err(EmueraError::code(
                "キャラ型変数には初期値を設定できません",
            ));
        }
        let explicit_size = size_num.first().copied().unwrap_or(0);
        wc.shift_next();
        let terms = {
            let mut pctx = ParseContext {
                config: ctx.config,
                constant: ctx.constant,
                idents: ctx.idents,
                diag: ctx.diag,
                allow_private_vars: ctx.private_var_defs,
                position: position.clone(),
            };
            parse_arguments(wc, ArgsEndWith::EoL, false, &mut pctx)?
        };
        if terms.is_empty() {
            return Err(EmueraError::code("配列の初期値は省略できません"));
        }
        if explicit_size > 0 {
            if terms.len() > explicit_size {
                return Err(EmueraError::code("初期値の数が配列のサイズを超えています"));
            }
            if is_const && terms.len() != explicit_size {
                return Err(EmueraError::code(
                    "定数の初期値の数が配列のサイズと一致しません",
                ));
            }
        }
        for opt_term in terms {
            let term = opt_term
                .ok_or_else(|| EmueraError::code("配列の初期値は省略できません"))?;
            let folded = restructure(term, ctx)?;
            if !folded.is_const_literal() {
                return Err(EmueraError::code("配列の初期値には定数のみ指定できます"));
            }
            let val = eval_expr(&folded, ctx)?;
            match (dims, val) {
                (true, Value::Str(s)) => default_str.push(s),
                (false, Value::Int(i)) => default_int.push(i),
                _ => {
                    return Err(EmueraError::code("変数の型と初期値の型が一致していません"));
                }
            }
        }
        if size_num.is_empty() {
            size_num.push(if dims {
                default_str.len()
            } else {
                default_int.len()
            });
        }
    }

    if !wc.eol() {
        return Err(EmueraError::Code {
            message: "書式が間違っています".to_string(),
            position,
        });
    }
    if size_num.is_empty() {
        size_num.push(1);
    }

    let dim = size_num.len();
    if is_const && dim > 1 {
        return Err(EmueraError::code(
            "CONSTキーワードが指定された変数を多次元配列にはできません",
        ));
    }
    if chara_data && dim > 2 {
        return Err(EmueraError::Code {
            message: "3次元以上のキャラ型変数を宣言することはできません".to_string(),
            position,
        });
    }
    if dim > 3 {
        return Err(EmueraError::Code {
            message: "4次元以上の配列変数を宣言することはできません".to_string(),
            position,
        });
    }

    if !is_ref {
        let mut total: u128 = 1;
        for &len in &size_num {
            total = total.saturating_mul(len as u128);
        }
        if total == 0 || total > 1_000_000 {
            return Err(EmueraError::Code {
                message: "ユーザー定義変数のサイズは1以上1000000以下でなければなりません"
                    .to_string(),
                position,
            });
        }
        if !is_private && is_savedata && !ctx.config.system_save_in_binary {
            if dims && dim > 1 {
                return Err(EmueraError::Code {
                    message: "文字列型の多次元配列変数にSAVEDATAフラグを付ける場合には「バイナリ型セーブ」オプションが必須です".to_string(),
                    position,
                });
            } else if chara_data {
                return Err(EmueraError::Code {
                    message: "キャラ型変数にSAVEDATAフラグを付ける場合には「バイナリ型セーブ」オプションが必須です".to_string(),
                    position,
                });
            }
        }
    }

    // C# HeaderFileLoader throws NotImplCodeEE for a global REF once Create has succeeded.
    if is_ref && !is_private {
        return Err(EmueraError::Code {
            message: "この機能は現バージョンでは使えません".to_string(),
            position,
        });
    }

    let scope = if is_private {
        if is_static {
            UserDefScope::Static
        } else {
            UserDefScope::PrivateDynamic
        }
    } else if is_global {
        UserDefScope::Global
    } else {
        UserDefScope::Static
    };

    Ok(UserDefinedVarDef {
        name,
        is_str: dims,
        is_savedata,
        is_global,
        is_const,
        is_ref,
        chara_data,
        scope,
        lengths: size_num,
        default_int,
        default_str,
    })
}
