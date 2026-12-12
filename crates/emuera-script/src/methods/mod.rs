mod em_args;
mod em_dt;
mod em_map;
mod em_xml;
pub mod chara;
pub mod id;
pub mod math;
pub mod runtime_bridge;
pub mod reflect;
pub mod string;
pub mod system;

use crate::ast::{Expr, VarTarget};
use crate::eval::restructure;
use crate::ident::IdentifierDictionary;
use crate::value::{EvalContext, Value, ValueType};
use emuera_core::{EmueraError, PositionRef};
pub use crate::value::{ColorMatrix, GraphicsCall};
use id::BuiltinMethodId;

pub fn check_builtin_args(
    id: BuiltinMethodId,
    name: &str,
    args: &[Option<Expr>],
    idents: &IdentifierDictionary,
) -> Result<(), EmueraError> {
    ensure_builtin_enabled(id, idents)?;
    match id {
        BuiltinMethodId::GetChara
        | BuiltinMethodId::GetSpChara
        | BuiltinMethodId::CsvName
        | BuiltinMethodId::CsvCallName
        | BuiltinMethodId::CsvNickName
        | BuiltinMethodId::CsvMasterName
        | BuiltinMethodId::CsvCStr
        | BuiltinMethodId::CsvBase
        | BuiltinMethodId::CsvAbl
        | BuiltinMethodId::CsvMark
        | BuiltinMethodId::CsvExp
        | BuiltinMethodId::CsvRelation
        | BuiltinMethodId::CsvTalent
        | BuiltinMethodId::CsvCFlag
        | BuiltinMethodId::CsvEquip
        | BuiltinMethodId::CsvJuel
        | BuiltinMethodId::FindChara
        | BuiltinMethodId::FindLastChara
        | BuiltinMethodId::ExistCsv
        | BuiltinMethodId::GetCsvNoByName
        | BuiltinMethodId::GetCsvNoByCallName
        | BuiltinMethodId::GetCsvNoByNickName
        | BuiltinMethodId::GetCsvNoByMasterName
        | BuiltinMethodId::VarSize
        | BuiltinMethodId::FindElement
        | BuiltinMethodId::FindLastElement
        | BuiltinMethodId::ArrayMSort => chara::check_args(id, name, args, idents),

        BuiltinMethodId::Rand
        | BuiltinMethodId::Min
        | BuiltinMethodId::Max
        | BuiltinMethodId::Abs
        | BuiltinMethodId::Power
        | BuiltinMethodId::Sqrt
        | BuiltinMethodId::Cbrt
        | BuiltinMethodId::Log
        | BuiltinMethodId::Log10
        | BuiltinMethodId::Exponent
        | BuiltinMethodId::Sign
        | BuiltinMethodId::Limit
        | BuiltinMethodId::SumArray
        | BuiltinMethodId::SumCArray
        | BuiltinMethodId::Match
        | BuiltinMethodId::CMatch
        | BuiltinMethodId::GroupMatch
        | BuiltinMethodId::NoSames
        | BuiltinMethodId::AllSames
        | BuiltinMethodId::MaxArray
        | BuiltinMethodId::MaxCArray
        | BuiltinMethodId::MinArray
        | BuiltinMethodId::MinCArray
        | BuiltinMethodId::GetBit
        | BuiltinMethodId::GetNum
        | BuiltinMethodId::ErdName
        | BuiltinMethodId::GetNumB
        | BuiltinMethodId::GetPalamLv
        | BuiltinMethodId::GetExpLv
        | BuiltinMethodId::InRange
        | BuiltinMethodId::InRangeArray
        | BuiltinMethodId::InRangeCArray => math::check_args(id, name, args, idents),

        BuiltinMethodId::StrLenS
        | BuiltinMethodId::StrLenSU
        | BuiltinMethodId::SubString
        | BuiltinMethodId::SubStringU
        | BuiltinMethodId::StrFind
        | BuiltinMethodId::StrFindU
        | BuiltinMethodId::StrCount
        | BuiltinMethodId::ToStr
        | BuiltinMethodId::ToInt
        | BuiltinMethodId::ToUpper
        | BuiltinMethodId::ToLower
        | BuiltinMethodId::ToHalf
        | BuiltinMethodId::ToFull
        | BuiltinMethodId::Replace
        | BuiltinMethodId::Unicode
        | BuiltinMethodId::UnicodeByte
        | BuiltinMethodId::Convert
        | BuiltinMethodId::IsNumeric
        | BuiltinMethodId::Escape
        | BuiltinMethodId::EncodeToUni
        | BuiltinMethodId::HashXxh32
        | BuiltinMethodId::CharAtU
        | BuiltinMethodId::StrForm
        | BuiltinMethodId::StrJoin
        | BuiltinMethodId::BarStr
        | BuiltinMethodId::MoneyStr
        | BuiltinMethodId::HtmlToPlainText
        | BuiltinMethodId::HtmlEscape => string::check_args(id, name, args),

        BuiltinMethodId::PrintCPerLine
        | BuiltinMethodId::PrintCLength
        | BuiltinMethodId::SaveNos
        | BuiltinMethodId::GetTime
        | BuiltinMethodId::GetTimes
        | BuiltinMethodId::GetMillisecond
        | BuiltinMethodId::GetSecond
        | BuiltinMethodId::GetConfig
        | BuiltinMethodId::GetConfigS
        | BuiltinMethodId::ColorFromName
        | BuiltinMethodId::ColorFromRgb
        | BuiltinMethodId::SaveText
        | BuiltinMethodId::LoadText => system::check_args(id, name, args),

        id if id.canonical_name().starts_with("XML_") => em_xml::check_args(id, name, args),
        id if id.canonical_name().starts_with("MAP_") => em_map::check_args(id, name, args),
        id if id.canonical_name().starts_with("DT_") => em_dt::check_args(id, name, args),
        id if reflect::handles(id) => reflect::check_args(id, name, args),
        _ => runtime_bridge::check_args(id, name, args),
    }
}

pub fn eval_builtin(
    id: BuiltinMethodId,
    args: &[Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<Value, EmueraError> {
    ensure_builtin_enabled(id, ctx.idents)?;
    match id {
        BuiltinMethodId::GetChara
        | BuiltinMethodId::GetSpChara
        | BuiltinMethodId::CsvName
        | BuiltinMethodId::CsvCallName
        | BuiltinMethodId::CsvNickName
        | BuiltinMethodId::CsvMasterName
        | BuiltinMethodId::CsvCStr
        | BuiltinMethodId::CsvBase
        | BuiltinMethodId::CsvAbl
        | BuiltinMethodId::CsvMark
        | BuiltinMethodId::CsvExp
        | BuiltinMethodId::CsvRelation
        | BuiltinMethodId::CsvTalent
        | BuiltinMethodId::CsvCFlag
        | BuiltinMethodId::CsvEquip
        | BuiltinMethodId::CsvJuel
        | BuiltinMethodId::FindChara
        | BuiltinMethodId::FindLastChara
        | BuiltinMethodId::ExistCsv
        | BuiltinMethodId::GetCsvNoByName
        | BuiltinMethodId::GetCsvNoByCallName
        | BuiltinMethodId::GetCsvNoByNickName
        | BuiltinMethodId::GetCsvNoByMasterName
        | BuiltinMethodId::VarSize
        | BuiltinMethodId::FindElement
        | BuiltinMethodId::FindLastElement
        | BuiltinMethodId::ArrayMSort => chara::eval(id, args, ctx),

        BuiltinMethodId::Rand
        | BuiltinMethodId::Min
        | BuiltinMethodId::Max
        | BuiltinMethodId::Abs
        | BuiltinMethodId::Power
        | BuiltinMethodId::Sqrt
        | BuiltinMethodId::Cbrt
        | BuiltinMethodId::Log
        | BuiltinMethodId::Log10
        | BuiltinMethodId::Exponent
        | BuiltinMethodId::Sign
        | BuiltinMethodId::Limit
        | BuiltinMethodId::SumArray
        | BuiltinMethodId::SumCArray
        | BuiltinMethodId::Match
        | BuiltinMethodId::CMatch
        | BuiltinMethodId::GroupMatch
        | BuiltinMethodId::NoSames
        | BuiltinMethodId::AllSames
        | BuiltinMethodId::MaxArray
        | BuiltinMethodId::MaxCArray
        | BuiltinMethodId::MinArray
        | BuiltinMethodId::MinCArray
        | BuiltinMethodId::GetBit
        | BuiltinMethodId::GetNum
        | BuiltinMethodId::ErdName
        | BuiltinMethodId::GetNumB
        | BuiltinMethodId::GetPalamLv
        | BuiltinMethodId::GetExpLv
        | BuiltinMethodId::InRange
        | BuiltinMethodId::InRangeArray
        | BuiltinMethodId::InRangeCArray => math::eval(id, args, ctx),

        BuiltinMethodId::StrLenS
        | BuiltinMethodId::StrLenSU
        | BuiltinMethodId::SubString
        | BuiltinMethodId::SubStringU
        | BuiltinMethodId::StrFind
        | BuiltinMethodId::StrFindU
        | BuiltinMethodId::StrCount
        | BuiltinMethodId::ToStr
        | BuiltinMethodId::ToInt
        | BuiltinMethodId::ToUpper
        | BuiltinMethodId::ToLower
        | BuiltinMethodId::ToHalf
        | BuiltinMethodId::ToFull
        | BuiltinMethodId::Replace
        | BuiltinMethodId::Unicode
        | BuiltinMethodId::UnicodeByte
        | BuiltinMethodId::Convert
        | BuiltinMethodId::IsNumeric
        | BuiltinMethodId::Escape
        | BuiltinMethodId::EncodeToUni
        | BuiltinMethodId::HashXxh32
        | BuiltinMethodId::CharAtU
        | BuiltinMethodId::StrForm
        | BuiltinMethodId::StrJoin
        | BuiltinMethodId::BarStr
        | BuiltinMethodId::MoneyStr
        | BuiltinMethodId::HtmlToPlainText
        | BuiltinMethodId::HtmlEscape => string::eval(id, args, ctx),

        BuiltinMethodId::PrintCPerLine
        | BuiltinMethodId::PrintCLength
        | BuiltinMethodId::SaveNos
        | BuiltinMethodId::GetTime
        | BuiltinMethodId::GetTimes
        | BuiltinMethodId::GetMillisecond
        | BuiltinMethodId::GetSecond
        | BuiltinMethodId::GetConfig
        | BuiltinMethodId::GetConfigS
        | BuiltinMethodId::ColorFromName
        | BuiltinMethodId::ColorFromRgb
        | BuiltinMethodId::SaveText
        | BuiltinMethodId::LoadText => system::eval(id, args, ctx),

        id if id.canonical_name().starts_with("XML_") => em_xml::eval(id, args, ctx),
        id if id.canonical_name().starts_with("MAP_") => em_map::eval(id, args, ctx),
        id if id.canonical_name().starts_with("DT_") => em_dt::eval(id, args, ctx),
        id if reflect::handles(id) => reflect::eval(id, args, ctx),
        _ => runtime_bridge::eval(id, args, ctx),
    }
}

fn ensure_builtin_enabled(
    id: BuiltinMethodId,
    idents: &IdentifierDictionary,
) -> Result<(), EmueraError> {
    if id.is_llm_opt_in() && !idents.llm_enabled() {
        return Err(EmueraError::code(format!(
            "{}を使うには#LLM_ENABLEが必要です",
            id.canonical_name()
        )));
    }
    Ok(())
}

pub fn unique_restructure_builtin(
    id: BuiltinMethodId,
    args: &mut [Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<bool, EmueraError> {
    match id {
        BuiltinMethodId::VarSize => {
            for arg in args.iter_mut().flatten() {
                let taken = std::mem::replace(arg, Expr::Null);
                *arg = restructure(taken, ctx)?;
            }
            let arg0_const = matches!(args.first().and_then(|a| a.as_ref()), Some(Expr::Str(_)));
            let arg1_const = args.len() < 2
                || args[1].is_none()
                || matches!(args[1], Some(Expr::Int(_)));
            if arg0_const && arg1_const {
                if let Some(Some(Expr::Str(name))) = args.first()
                    // Private variables (incl. `REF` parameters) and local variables
                    // (`LOCAL`/`LOCALS`/`ARG`/`ARGS`, whose size can be overridden per
                    // function by `#LOCALSIZE`/`#LOCALSSIZE`) are resolved at run time.
                    && let Ok(Some(resolved)) = ctx.idents.resolve_variable(name, None, ctx.private_var_defs)
                    && matches!(
                        resolved,
                        crate::ident::ResolvedVariable::UserPrivate(_)
                            | crate::ident::ResolvedVariable::Local(_)
                    )
                {
                    return Ok(false);
                }
                return Ok(true);
            }
            Ok(false)
        }
        BuiltinMethodId::GetNum | BuiltinMethodId::GetNumB | BuiltinMethodId::ErdName => {
            let start = if id == BuiltinMethodId::GetNumB { 0 } else { 1 };
            for arg in args.iter_mut().skip(start).flatten() {
                let taken = std::mem::replace(arg, Expr::Null);
                *arg = restructure(taken, ctx)?;
            }
            // ERH declarations are evaluated before loading ERD mappings.
            let erd_ready = !ctx.config.use_erd
                || ctx.private_var_defs.is_some()
                || !ctx.constant.erd.dims.is_empty();
            let variable_ready = match args.first().and_then(Option::as_ref) {
                Some(Expr::Var(var)) => match var.target {
                    VarTarget::Builtin(_) | VarTarget::Local { .. } => true,
                    VarTarget::UserGlobal { .. } | VarTarget::UserChara { .. } => erd_ready,
                    VarTarget::UserPrivate { .. } => false,
                },
                Some(Expr::Str(name)) if id == BuiltinMethodId::GetNumB => {
                    use crate::ident::ResolvedVariable;
                    match ctx.idents.resolve_variable(name, None, None)? {
                        Some(ResolvedVariable::UserGlobal(_) | ResolvedVariable::UserChara { .. }) => erd_ready,
                        _ => true,
                    }
                }
                _ => false,
            };
            let key_ready = match args.get(1).and_then(Option::as_ref) {
                Some(Expr::Int(_)) => id == BuiltinMethodId::ErdName,
                Some(Expr::Str(_)) => id != BuiltinMethodId::ErdName,
                _ => false,
            };
            let dim_ready = matches!(args.get(2).and_then(Option::as_ref), None | Some(Expr::Int(_)));
            Ok(variable_ready && key_ready && dim_ready)
        }
        BuiltinMethodId::FindElement | BuiltinMethodId::FindLastElement => {
            let mut is_const = if let Some(Some(Expr::Var(v))) = args.first() {
                v.is_const
            } else {
                false
            };
            if let Some(Some(arg0)) = args.first_mut() {
                let taken = std::mem::replace(arg0, Expr::Null);
                *arg0 = restructure_var_keeping_var(taken, ctx)?;
            }
            for arg in args.iter_mut().skip(1).flatten() {
                let taken = std::mem::replace(arg, Expr::Null);
                let folded = restructure(taken, ctx)?;
                if is_const && !folded.is_const_literal() {
                    is_const = false;
                }
                *arg = folded;
            }
            Ok(is_const)
        }
        BuiltinMethodId::StrJoin => {
            let mut is_const = if let Some(Some(Expr::Var(v))) = args.first() {
                v.is_const
            } else {
                false
            };
            if let Some(Some(arg0)) = args.first_mut() {
                let taken = std::mem::replace(arg0, Expr::Null);
                *arg0 = restructure_var_keeping_var(taken, ctx)?;
            }
            for arg in args.iter_mut().skip(1).flatten() {
                let taken = std::mem::replace(arg, Expr::Null);
                let folded = restructure(taken, ctx)?;
                is_const &= folded.is_const_literal();
                *arg = folded;
            }
            Ok(is_const)
        }
        BuiltinMethodId::StrForm => {
            if let Some(Some(arg0)) = args.first_mut() {
                // Only fold if arg0 was originally a constant literal or const var;
                // Private mod v5/v5.1: NEVER fold non-const variable arguments.
                let is_const_var = matches!(arg0, Expr::Var(v) if v.is_const);
                let is_literal = matches!(arg0, Expr::Str(_));
                if !is_literal && !is_const_var {
                    let taken = std::mem::replace(arg0, Expr::Null);
                    *arg0 = restructure(taken, ctx)?;
                    return Ok(false);
                }
                let taken = std::mem::replace(arg0, Expr::Null);
                *arg0 = restructure(taken, ctx)?;
                let Some(Expr::Str(template)) = args[0].as_ref() else {
                    return Ok(false);
                };
                let mut pctx = crate::parser::ParseContext {
                    config: ctx.config,
                    constant: ctx.constant,
                    idents: ctx.idents,
                    diag: ctx.diag,
                    allow_private_vars: ctx.private_var_defs,
                    position: ctx.position.map(PositionRef::to_owned),
                };
                if let Ok(sf) = crate::parser::parse_str_form_str(template, &mut pctx) {
                    return Ok(sf.is_const());
                }
            }
            Ok(false)
        }
        BuiltinMethodId::SumArray
        | BuiltinMethodId::MaxArray
        | BuiltinMethodId::MinArray
        | BuiltinMethodId::InRangeArray => {
            if let Some(Some(arg0)) = args.first_mut() {
                let taken = std::mem::replace(arg0, Expr::Null);
                *arg0 = restructure_var_keeping_var(taken, ctx)?;
            }
            for arg in args.iter_mut().skip(1).flatten() {
                let taken = std::mem::replace(arg, Expr::Null);
                *arg = restructure(taken, ctx)?;
            }
            Ok(false)
        }
        BuiltinMethodId::Replace => {
            if let Some(Some(mode_arg)) = args.get_mut(3) {
                let taken = std::mem::replace(mode_arg, Expr::Null);
                *mode_arg = restructure(taken, ctx)?;
            }
            let maybe_mode1 = match args.get(3).and_then(Option::as_ref) {
                None => false,
                Some(Expr::Int(m)) => *m == 1,
                Some(_) => true,
            };
            let mut all_const = true;
            for (i, arg) in args.iter_mut().enumerate() {
                if i == 3 {
                    if let Some(m) = arg.as_ref()
                        && !m.is_const_literal()
                    {
                        all_const = false;
                    }
                    continue;
                }
                if let Some(inner) = arg.take() {
                    let folded = if i == 2 && maybe_mode1 {
                        restructure_var_keeping_var(inner, ctx)?
                    } else {
                        restructure(inner, ctx)?
                    };
                    if !folded.is_const_literal() {
                        all_const = false;
                    }
                    *arg = Some(folded);
                }
            }
            Ok(all_const && !maybe_mode1)
        }
        id if matches!(id, BuiltinMethodId::Match | BuiltinMethodId::CMatch | BuiltinMethodId::ArrayMSort | BuiltinMethodId::ArrayMSortEx)
            || ["XML_", "MAP_", "DT_"].iter().any(|prefix| id.canonical_name().starts_with(prefix)) => {
            for arg in args.iter_mut().flatten() {
                let taken = std::mem::replace(arg, Expr::Null);
                *arg = restructure_var_keeping_var(taken, ctx)?;
            }
            Ok(false)
        }
        BuiltinMethodId::GDrawG => {
            let len = args.len();
            for (i, arg) in args.iter_mut().enumerate() {
                if let Some(inner) = arg.take() {
                    *arg = Some(if i == 10 && i < len {
                        restructure_var_keeping_var(inner, ctx)?
                    } else {
                        restructure(inner, ctx)?
                    });
                }
            }
            Ok(false)
        }
        BuiltinMethodId::GDrawSprite => {
            for (i, arg) in args.iter_mut().enumerate() {
                if let Some(inner) = arg.take() {
                    *arg = Some(if i == 6 {
                        restructure_var_keeping_var(inner, ctx)?
                    } else {
                        restructure(inner, ctx)?
                    });
                }
            }
            Ok(false)
        }
        _ => Ok(false),
    }
}

/// Restructures only the subscript arguments of a `Expr::Var` without collapsing a const variable into a literal.
fn restructure_var_keeping_var(expr: Expr, ctx: &mut EvalContext<'_>) -> Result<Expr, EmueraError> {
    if let Expr::Var(mut v) = expr {
        for arg in &mut v.args {
            let taken = std::mem::replace(arg, Expr::Null);
            *arg = restructure(taken, ctx)?;
        }
        return Ok(Expr::Var(v));
    }
    restructure(expr, ctx)
}

pub(crate) fn check_fixed_types(
    name: &str,
    args: &[Option<Expr>],
    expected: &[ValueType],
) -> Result<(), EmueraError> {
    if args.len() != expected.len() {
        return Err(EmueraError::code(format!(
            "{name}関数の引数の数が正しくありません({}個必要ですが{}個指定されています)",
            expected.len(),
            args.len()
        )));
    }
    for (i, (arg, &ty)) in args.iter().zip(expected.iter()).enumerate() {
        let Some(expr) = arg else {
            return Err(EmueraError::code(format!(
                "{name}関数の{}番目の引数は省略できません",
                i + 1
            )));
        };
        if expr.value_type() != ty {
            return Err(EmueraError::code(format!(
                "{name}関数の{}番目の引数の型が正しくありません",
                i + 1
            )));
        }
    }
    Ok(())
}

pub(crate) fn check_min_max(name: &str, args: &[Option<Expr>], min: usize, max: usize) -> Result<(), EmueraError> {
    if args.len() < min {
        return Err(EmueraError::code(format!(
            "{name}関数には少なくとも{min}つの引数が必要です"
        )));
    }
    if args.len() > max {
        return Err(EmueraError::code(format!("{name}関数の引数が多すぎます")));
    }
    Ok(())
}

pub(crate) fn require_arg(
    name: &str,
    args: &[Option<Expr>],
    idx: usize,
    ty: ValueType,
) -> Result<(), EmueraError> {
    let Some(expr) = args.get(idx).and_then(|a| a.as_ref()) else {
        return Err(EmueraError::code(format!(
            "{name}関数の{}番目の引数は省略できません",
            idx + 1
        )));
    };
    if expr.value_type() != ty {
        return Err(EmueraError::code(format!(
            "{name}関数の{}番目の引数の型が正しくありません",
            idx + 1
        )));
    }
    Ok(())
}

pub(crate) fn optional_arg(
    name: &str,
    args: &[Option<Expr>],
    idx: usize,
    ty: ValueType,
) -> Result<(), EmueraError> {
    if let Some(Some(expr)) = args.get(idx)
        && expr.value_type() != ty
    {
        return Err(EmueraError::code(format!(
            "{name}関数の{}番目の引数の型が正しくありません",
            idx + 1
        )));
    }
    Ok(())
}
