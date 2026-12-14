use crate::ast::{Expr, VariableRef};
use crate::eval::{eval_int, eval_str};
use crate::value::{ColorMatrix, GraphicsCall};
use crate::var_eval;
use crate::methods::id::BuiltinMethodId;
use crate::methods::{check_fixed_types, check_min_max, optional_arg, require_arg};
use crate::value::{EvalContext, Value, ValueType};
use emuera_core::{EmueraError, ScriptPosition, WarningLevel};
use emuera_data::{CharacterData, ConstantData, CsvNameTable, UserDefCharaArray, UserDefinedVarStorage, VariableCode, VariableData};
use std::collections::HashSet;

pub fn check_args(
    id: BuiltinMethodId,
    name: &str,
    args: &[Option<Expr>],
) -> Result<(), EmueraError> {
    match id {
        BuiltinMethodId::MouseB | BuiltinMethodId::GetTextBox => {
            check_fixed_types(name, args, &[])
        }
        BuiltinMethodId::SetTextBox => check_fixed_types(name, args, &[ValueType::Str]),
        BuiltinMethodId::FlowInput => {
            check_min_max(name, args, 1, 4)?;
            require_arg(name, args, 0, ValueType::Int)?;
            (1..args.len()).try_for_each(|i| optional_arg(name, args, i, ValueType::Int))
        }
        BuiltinMethodId::FlowInputs => {
            check_min_max(name, args, 1, 2)?;
            require_arg(name, args, 0, ValueType::Int)?;
            optional_arg(name, args, 1, ValueType::Str)
        }
        BuiltinMethodId::LlmReady
        | BuiltinMethodId::LlmImageReady
        | BuiltinMethodId::LlmLastError => {
            check_fixed_types(name, args, &[])
        }
        BuiltinMethodId::LlmCharaBrief => check_fixed_types(name, args, &[ValueType::Int]),
        BuiltinMethodId::LlmCharaProfile => {
            check_min_max(name, args, 1, 2)?;
            require_arg(name, args, 0, ValueType::Int)?;
            optional_arg(name, args, 1, ValueType::Int)
        }
        BuiltinMethodId::LlmEscapeHtml | BuiltinMethodId::LlmHistoryCount => check_fixed_types(name, args, &[ValueType::Str]),
        BuiltinMethodId::LlmMemCount => {
            check_min_max(name, args, 0, 1)?;
            optional_arg(name, args, 0, ValueType::Str)
        }
        BuiltinMethodId::LlmJsonInt | BuiltinMethodId::LlmJsonStr | BuiltinMethodId::LlmJsonBool => {
            check_min_max(name, args, 1, 2)?;
            require_arg(name, args, 0, ValueType::Str)?;
            optional_arg(name, args, 1, id.return_type())
        }

        BuiltinMethodId::IsSkip
        | BuiltinMethodId::MouseSkip
        | BuiltinMethodId::MesSkip
        | BuiltinMethodId::GetColor
        | BuiltinMethodId::GetDefColor
        | BuiltinMethodId::GetFocusColor
        | BuiltinMethodId::GetBgColor
        | BuiltinMethodId::GetDefBgColor
        | BuiltinMethodId::GetStyle
        | BuiltinMethodId::GetFont
        | BuiltinMethodId::CurrentAlign
        | BuiltinMethodId::CurrentRedraw
        | BuiltinMethodId::LineIsEmpty
        | BuiltinMethodId::HtmlPopPrintingStr
        | BuiltinMethodId::ClientWidth
        | BuiltinMethodId::ClientHeight
        | BuiltinMethodId::MouseX
        | BuiltinMethodId::MouseY
        | BuiltinMethodId::IsActive
        | BuiltinMethodId::CbgClear
        | BuiltinMethodId::CbgClearButton => check_fixed_types(name, args, &[]),

        BuiltinMethodId::ChkFont | BuiltinMethodId::GetLineStr => {
            check_fixed_types(name, args, &[ValueType::Str])
        }

        BuiltinMethodId::HtmlGetPrintedStr => {
            check_min_max(name, args, 0, 1)?;
            optional_arg(name, args, 0, ValueType::Int)
        }

        // Phase 6/7 bridge methods: validate well-known signatures cleanly
        BuiltinMethodId::ChkData => check_fixed_types(name, args, &[ValueType::Int]),
        BuiltinMethodId::ChkCharaData => check_fixed_types(name, args, &[ValueType::Str]),
        BuiltinMethodId::FindCharaData => {
            check_min_max(name, args, 0, 1)?;
            if let Some(Some(_)) = args.first() {
                require_arg(name, args, 0, ValueType::Str)?;
            }
            Ok(())
        }
        BuiltinMethodId::GetKey
        | BuiltinMethodId::GetKeyTriggered
        | BuiltinMethodId::SetAnimeTimer
        | BuiltinMethodId::GCreated
        | BuiltinMethodId::GWidth
        | BuiltinMethodId::GHeight
        | BuiltinMethodId::GDispose => check_fixed_types(name, args, &[ValueType::Int]),

        BuiltinMethodId::SpriteCreated
        | BuiltinMethodId::SpriteWidth
        | BuiltinMethodId::SpriteHeight
        | BuiltinMethodId::SpritePosX
        | BuiltinMethodId::SpritePosY
        | BuiltinMethodId::SpriteDispose => check_fixed_types(name, args, &[ValueType::Str]),

        BuiltinMethodId::SpriteMove | BuiltinMethodId::SpriteSetPos => {
            check_fixed_types(name, args, &[ValueType::Str, ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::SpriteGetColor => {
            check_fixed_types(name, args, &[ValueType::Str, ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::GGetColor => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::GCreate => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::GCreateFromFile => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Str])
        }
        BuiltinMethodId::GClear | BuiltinMethodId::GSetBrush => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::GSetColor => check_fixed_types(
            name,
            args,
            &[ValueType::Int, ValueType::Int, ValueType::Int, ValueType::Int],
        ),
        BuiltinMethodId::GFillRectangle => check_fixed_types(
            name,
            args,
            &[
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
            ],
        ),
        // Kept as the documented (ID, color, width) form: 1824+v24's GraphicsSetPenMethod declares
        // only two arguments, which makes the three-argument form unusable there (EE fixes it).
        BuiltinMethodId::GSetPen => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::GSetFont => {
            check_arg_counts(name, args, &[3, 4])?;
            require_arg(name, args, 0, ValueType::Int)?;
            require_arg(name, args, 1, ValueType::Str)?;
            (2..args.len()).try_for_each(|i| require_arg(name, args, i, ValueType::Int))
        }
        BuiltinMethodId::GDrawText => {
            check_arg_counts(name, args, &[2, 4])?;
            require_arg(name, args, 0, ValueType::Int)?;
            require_arg(name, args, 1, ValueType::Str)?;
            (2..args.len()).try_for_each(|i| require_arg(name, args, i, ValueType::Int))
        }
        BuiltinMethodId::GDrawLine => check_fixed_types(name, args, &[ValueType::Int; 5]),
        BuiltinMethodId::GDashStyle => check_fixed_types(name, args, &[ValueType::Int; 3]),
        BuiltinMethodId::GDrawGWithRotate => {
            check_arg_counts(name, args, &[3, 5])?;
            (0..args.len()).try_for_each(|i| require_arg(name, args, i, ValueType::Int))
        }
        BuiltinMethodId::GGetFont
        | BuiltinMethodId::GGetFontSize
        | BuiltinMethodId::GGetFontStyle
        | BuiltinMethodId::GGetPen
        | BuiltinMethodId::GGetPenWidth
        | BuiltinMethodId::GGetBrush => check_fixed_types(name, args, &[ValueType::Int]),
        BuiltinMethodId::GGetTextSize => {
            check_arg_counts(name, args, &[3, 4])?;
            require_arg(name, args, 0, ValueType::Str)?;
            require_arg(name, args, 1, ValueType::Str)?;
            (2..args.len()).try_for_each(|i| require_arg(name, args, i, ValueType::Int))
        }
        BuiltinMethodId::SpriteDisposeAll => {
            check_arg_counts(name, args, &[0, 1])?;
            (0..args.len()).try_for_each(|i| require_arg(name, args, i, ValueType::Int))
        }
        BuiltinMethodId::ExistSound => check_fixed_types(name, args, &[ValueType::Str]),
        BuiltinMethodId::GDrawSprite => {
            check_arg_counts(name, args, &[2, 4, 6, 7])?;
            require_arg(name, args, 0, ValueType::Int)?;
            require_arg(name, args, 1, ValueType::Str)?;
            for i in 2..args.len().min(6) {
                require_arg(name, args, i, ValueType::Int)?;
            }
            if args.len() == 7 {
                check_matrix_var_arg(name, args, 6)?;
            }
            Ok(())
        }
        BuiltinMethodId::GDrawG => {
            check_min_max(name, args, 10, 11)?;
            for i in 0..10 {
                require_arg(name, args, i, ValueType::Int)?;
            }
            if args.len() == 11 {
                check_matrix_var_arg(name, args, 10)?;
            }
            Ok(())
        }
        BuiltinMethodId::GDrawGWithMask => check_fixed_types(name, args, &[ValueType::Int; 5]),
        BuiltinMethodId::SpriteCreate => {
            check_arg_counts(name, args, &[2, 6])?;
            require_arg(name, args, 0, ValueType::Str)?;
            for i in 1..args.len() {
                require_arg(name, args, i, ValueType::Int)?;
            }
            Ok(())
        }
        BuiltinMethodId::SpriteAnimeCreate => {
            check_fixed_types(name, args, &[ValueType::Str, ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::SpriteAnimeAddFrame => check_fixed_types(
            name,
            args,
            &[
                ValueType::Str,
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
            ],
        ),
        BuiltinMethodId::CbgSetG => check_fixed_types(
            name,
            args,
            &[ValueType::Int, ValueType::Int, ValueType::Int, ValueType::Int],
        ),
        BuiltinMethodId::CbgSetSprite => check_fixed_types(
            name,
            args,
            &[ValueType::Str, ValueType::Int, ValueType::Int, ValueType::Int],
        ),
        BuiltinMethodId::CbgSetBMapG => check_fixed_types(name, args, &[ValueType::Int]),
        BuiltinMethodId::CbgSetButtonSprite => {
            check_min_max(name, args, 6, 7)?;
            let types = [
                ValueType::Int,
                ValueType::Str,
                ValueType::Str,
                ValueType::Int,
                ValueType::Int,
                ValueType::Int,
                ValueType::Str,
            ];
            for (i, ty) in types.iter().enumerate().take(args.len()) {
                require_arg(name, args, i, *ty)?;
            }
            Ok(())
        }
        BuiltinMethodId::CbgRemoveRange => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int])
        }
        BuiltinMethodId::CbgRemoveBMap => check_fixed_types(name, args, &[]),
        BuiltinMethodId::GSave | BuiltinMethodId::GLoad => {
            check_fixed_types(name, args, &[ValueType::Int, ValueType::Int])
        }
        _ => Err(EmueraError::exe(format!(
            "runtime_bridge::check_args called with unknown method {name}"
        ))),
    }
}

fn check_arg_counts(
    name: &str,
    args: &[Option<Expr>],
    allowed: &[usize],
) -> Result<(), EmueraError> {
    if allowed.contains(&args.len()) {
        return Ok(());
    }
    let list = allowed
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join("または");
    Err(EmueraError::code(format!(
        "{name}関数の引数の数が正しくありません({list}個必要ですが{}個指定されています)",
        args.len()
    )))
}

fn check_matrix_var_arg(name: &str, args: &[Option<Expr>], idx: usize) -> Result<(), EmueraError> {
    let Some(Some(arg)) = args.get(idx) else {
        return Err(EmueraError::code(format!(
            "{name}関数の{}番目の引数は省略できません",
            idx + 1
        )));
    };
    let Expr::Var(v) = arg else {
        return Err(EmueraError::code(format!(
            "{name}関数の{}番目の引数が変数ではありません",
            idx + 1
        )));
    };
    if v.value_type != ValueType::Int || !(v.dimensions == 2 || v.dimensions == 3) {
        return Err(EmueraError::code(format!(
            "{name}関数の{}番目の引数が2次元または3次元の数値配列変数ではありません",
            idx + 1
        )));
    }
    Ok(())
}

/// Reads a 5x5 color matrix (`cm[x][y] = value / 256.0`) from a 2D/3D Int array (`ReadColormatrix`).
pub fn read_color_matrix(
    name: &str,
    var: &VariableRef,
    ctx: &mut EvalContext<'_>,
) -> Result<ColorMatrix, EmueraError> {
    let indices = var_eval::eval_var_indices(var, ctx)?;
    let lengths = var_eval::var_lengths(var, ctx)?;
    let bad = || EmueraError::code(format!("{name}関数のカラーマトリクス配列の範囲が不正です"));
    let prefix: Vec<i64>;
    let (e1, e2): (i64, i64);
    let (dim0, dim1): (usize, usize);
    match (var.is_chara, var.dimensions) {
        (true, 2) => {
            if indices.len() != 3 || lengths.len() < 2 {
                return Err(bad());
            }
            var_eval::check_single_index(var, 0, indices[0], ctx)?;
            prefix = vec![indices[0]];
            (e1, e2) = (indices[1], indices[2]);
            (dim0, dim1) = (lengths[0], lengths[1]);
        }
        (false, 2) => {
            if indices.len() != 2 || lengths.len() < 2 {
                return Err(bad());
            }
            prefix = Vec::new();
            (e1, e2) = (indices[0], indices[1]);
            (dim0, dim1) = (lengths[0], lengths[1]);
        }
        (false, 3) => {
            if indices.len() != 3 || lengths.len() < 3 {
                return Err(bad());
            }
            if indices[0] < 0 || indices[0] as usize >= lengths[0] {
                return Err(bad());
            }
            prefix = vec![indices[0]];
            (e1, e2) = (indices[1], indices[2]);
            (dim0, dim1) = (lengths[1], lengths[2]);
        }
        (true, 3) => {
            return Err(EmueraError::NotImpl {
                message: format!("{name}関数は3次元キャラ配列のカラーマトリクスに対応していません"),
                position: ctx.position.map(emuera_core::PositionRef::to_owned),
            });
        }
        _ => return Err(bad()),
    }
    // For 3D globals `dim0`/`dim1` are the 2nd and 3rd dimension lengths (the 1st was checked above).
    // For 2D arrays `dim0`/`dim1` are the two dimension lengths.
    if e1 < 0 || e2 < 0 || e1 as usize + 5 > dim0 || e2 as usize + 5 > dim1 {
        return Err(bad());
    }
    let mut cm = [[0f32; 5]; 5];
    for (x, row) in cm.iter_mut().enumerate() {
        for (y, cell) in row.iter_mut().enumerate() {
            let mut idx = prefix.clone();
            idx.push(e1 + x as i64);
            idx.push(e2 + y as i64);
            *cell = var_eval::get_var_int_at(var, &idx, ctx)? as f32 / 256.0;
        }
    }
    Ok(cm)
}

fn arg_int(args: &[Option<Expr>], i: usize, ctx: &mut EvalContext<'_>) -> Result<i64, EmueraError> {
    match args.get(i).and_then(|a| a.as_ref()) {
        Some(e) => eval_int(e, ctx),
        None => Err(EmueraError::code(format!("{}番目の引数は省略できません", i + 1))),
    }
}

fn arg_str(
    args: &[Option<Expr>],
    i: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<String, EmueraError> {
    match args.get(i).and_then(|a| a.as_ref()) {
        Some(e) => eval_str(e, ctx),
        None => Err(EmueraError::code(format!("{}番目の引数は省略できません", i + 1))),
    }
}

fn arg_matrix(
    id: BuiltinMethodId,
    args: &[Option<Expr>],
    i: usize,
    ctx: &mut EvalContext<'_>,
) -> Result<Option<ColorMatrix>, EmueraError> {
    match args.get(i).and_then(|a| a.as_ref()) {
        Some(Expr::Var(v)) => Ok(Some(read_color_matrix(id.canonical_name(), v, ctx)?)),
        Some(_) => Err(EmueraError::code(format!(
            "{}関数の{}番目の引数が変数ではありません",
            id.canonical_name(),
            i + 1
        ))),
        None => Ok(None),
    }
}

/// C# ReadGraphics errors carry the method name: "{name}関数:GraphicsIDに負の値(..)が指定されました".
fn graphics_err(id: BuiltinMethodId, e: EmueraError) -> EmueraError {
    let msg = e.to_string();
    if msg.starts_with("GraphicsID") || msg.starts_with("ColorARGB") {
        EmueraError::code(format!("{}関数:{msg}", id.canonical_name()))
    } else {
        e
    }
}

fn build_graphics_call(
    id: BuiltinMethodId,
    args: &[Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<GraphicsCall, EmueraError> {
    use BuiltinMethodId as M;
    use GraphicsCall as G;
    macro_rules! i {
        ($n:expr) => {
            arg_int(args, $n, ctx)?
        };
    }
    macro_rules! s {
        ($n:expr) => {
            arg_str(args, $n, ctx)?
        };
    }
    Ok(match id {
        M::GCreated => G::GCreated { id: i!(0) },
        M::GCreate => G::GCreate { id: i!(0), width: i!(1), height: i!(2) },
        M::GCreateFromFile => G::GCreateFromFile { id: i!(0), path: s!(1) },
        M::GDispose => G::GDispose { id: i!(0) },
        M::GWidth => G::GWidth { id: i!(0) },
        M::GHeight => G::GHeight { id: i!(0) },
        M::GClear => G::GClear { id: i!(0), argb: i!(1) },
        M::GFillRectangle => G::GFillRectangle { id: i!(0), x: i!(1), y: i!(2), w: i!(3), h: i!(4) },
        M::GSetColor => G::GSetColor { id: i!(0), argb: i!(1), x: i!(2), y: i!(3) },
        M::GGetColor => G::GGetColor { id: i!(0), x: i!(1), y: i!(2) },
        M::GSetBrush => G::GSetBrush { id: i!(0), argb: i!(1) },
        M::GSetFont => G::GSetFont {
            id: i!(0),
            name: s!(1),
            size: i!(2),
            style: if args.len() > 3 { i!(3) } else { 0 },
        },
        M::GDrawText => G::GDrawText {
            id: i!(0),
            text: s!(1),
            x: if args.len() > 2 { i!(2) } else { 0 },
            y: if args.len() > 3 { i!(3) } else { 0 },
        },
        M::GDrawLine => G::GDrawLine { id: i!(0), x0: i!(1), y0: i!(2), x1: i!(3), y1: i!(4) },
        M::GDashStyle => G::GDashStyle { id: i!(0), style: i!(1), cap: i!(2) },
        M::GDrawGWithRotate => G::GDrawGWithRotate {
            id: i!(0),
            src_id: i!(1),
            angle: i!(2),
            x: if args.len() > 3 { Some(i!(3)) } else { None },
            y: if args.len() > 4 { Some(i!(4)) } else { None },
        },
        M::GGetFontSize => G::GGetFontSize { id: i!(0) },
        M::GGetFontStyle => G::GGetFontStyle { id: i!(0) },
        M::GGetPen => G::GGetPen { id: i!(0) },
        M::GGetPenWidth => G::GGetPenWidth { id: i!(0) },
        M::GGetBrush => G::GGetBrush { id: i!(0) },
        M::SpriteDisposeAll => G::SpriteDisposeAll { include_csv: args.first().is_some_and(Option::is_some) && i!(0) != 0 },
        M::GSetPen => G::GSetPen { id: i!(0), argb: i!(1), width: i!(2) },
        M::GDrawSprite => {
            let gid = i!(0);
            let name = s!(1);
            let (x, y) = if args.len() >= 4 { (i!(2), i!(3)) } else { (0, 0) };
            let size = if args.len() >= 6 { Some((i!(4), i!(5))) } else { None };
            let color_matrix = if args.len() >= 7 { arg_matrix(id, args, 6, ctx)? } else { None };
            G::GDrawSprite { id: gid, name, x, y, size, color_matrix }
        }
        M::GDrawG => {
            let gid = i!(0);
            let src_id = i!(1);
            let (dest_x, dest_y, dest_w, dest_h) = (i!(2), i!(3), i!(4), i!(5));
            let (src_x, src_y, src_w, src_h) = (i!(6), i!(7), i!(8), i!(9));
            let color_matrix = if args.len() >= 11 { arg_matrix(id, args, 10, ctx)? } else { None };
            G::GDrawG {
                id: gid,
                src_id,
                dest_x,
                dest_y,
                dest_w,
                dest_h,
                src_x,
                src_y,
                src_w,
                src_h,
                color_matrix,
            }
        }
        M::GDrawGWithMask => {
            G::GDrawGWithMask { id: i!(0), src_id: i!(1), mask_id: i!(2), dest_x: i!(3), dest_y: i!(4) }
        }
        M::GSave => G::GSave { id: i!(0), file_no: i!(1) },
        M::GLoad => G::GLoad { id: i!(0), file_no: i!(1) },
        M::SpriteCreate => {
            let name = s!(0);
            let gid = i!(1);
            let rect = if args.len() >= 6 { Some((i!(2), i!(3), i!(4), i!(5))) } else { None };
            G::SpriteCreate { name, gid, rect }
        }
        M::SpriteCreated => G::SpriteCreated { name: s!(0) },
        M::SpriteDispose => G::SpriteDispose { name: s!(0) },
        M::SpriteWidth => G::SpriteWidth { name: s!(0) },
        M::SpriteHeight => G::SpriteHeight { name: s!(0) },
        M::SpritePosX => G::SpritePosX { name: s!(0) },
        M::SpritePosY => G::SpritePosY { name: s!(0) },
        M::SpriteMove => G::SpriteMove { name: s!(0), x: i!(1), y: i!(2) },
        M::SpriteSetPos => G::SpriteSetPos { name: s!(0), x: i!(1), y: i!(2) },
        M::SpriteGetColor => G::SpriteGetColor { name: s!(0), x: i!(1), y: i!(2) },
        M::SpriteAnimeCreate => G::SpriteAnimeCreate { name: s!(0), width: i!(1), height: i!(2) },
        M::SpriteAnimeAddFrame => G::SpriteAnimeAddFrame {
            name: s!(0),
            gid: i!(1),
            x: i!(2),
            y: i!(3),
            w: i!(4),
            h: i!(5),
            offset_x: i!(6),
            offset_y: i!(7),
            delay: i!(8),
        },
        M::CbgSetG => G::CbgSetG { gid: i!(0), x: i!(1), y: i!(2), zdepth: i!(3) },
        M::CbgSetSprite => G::CbgSetSprite { name: s!(0), x: i!(1), y: i!(2), zdepth: i!(3) },
        M::CbgSetBMapG => G::CbgSetBMapG { gid: i!(0) },
        M::CbgSetButtonSprite => {
            let button = i!(0);
            let img_n = s!(1);
            let img_b = s!(2);
            let (x, y, zdepth) = (i!(3), i!(4), i!(5));
            let tooltip = if args.len() >= 7 { Some(s!(6)) } else { None };
            G::CbgSetButtonSprite { button, img_n, img_b, x, y, zdepth, tooltip }
        }
        M::CbgClear => G::CbgClear,
        M::CbgClearButton => G::CbgClearButton,
        M::CbgRemoveRange => G::CbgRemoveRange { zmin: i!(0), zmax: i!(1) },
        M::CbgRemoveBMap => G::CbgRemoveBMap,
        _ => return Err(not_impl_bridge(id, &ctx.position.map(emuera_core::PositionRef::to_owned))),
    })
}

#[derive(Clone)]
enum ExposedVal {
    Int(i64),
    Str(String),
}

fn csv_table_for_var(code: VariableCode) -> Option<CsvNameTable> {
    Some(match code {
        VariableCode::ABL => CsvNameTable::Abl,
        VariableCode::EXP => CsvNameTable::Exp,
        VariableCode::TALENT => CsvNameTable::Talent,
        VariableCode::PALAM => CsvNameTable::Palam,
        VariableCode::MARK => CsvNameTable::Mark,
        VariableCode::ITEM => CsvNameTable::Item,
        VariableCode::BASE | VariableCode::MAXBASE => CsvNameTable::Base,
        VariableCode::SOURCE => CsvNameTable::Source,
        VariableCode::EX => CsvNameTable::Ex,
        VariableCode::EQUIP => CsvNameTable::Equip,
        VariableCode::TEQUIP => CsvNameTable::Tequip,
        VariableCode::FLAG => CsvNameTable::Flag,
        VariableCode::TFLAG => CsvNameTable::Tflag,
        VariableCode::CFLAG => CsvNameTable::Cflag,
        VariableCode::TCVAR => CsvNameTable::Tcvar,
        VariableCode::CSTR => CsvNameTable::Cstr,
        VariableCode::STAIN => CsvNameTable::Stain,
        VariableCode::STR => CsvNameTable::StrName,
        VariableCode::TSTR => CsvNameTable::TstrName,
        VariableCode::SAVESTR => CsvNameTable::SaveStrName,
        VariableCode::GLOBAL => CsvNameTable::Global,
        VariableCode::GLOBALS => CsvNameTable::Globals,
        _ => return None,
    })
}

fn scalar_chara_str(chara: &CharacterData, code: VariableCode) -> Option<&str> {
    match code {
        VariableCode::NAME => Some(chara.name()),
        VariableCode::CALLNAME => Some(chara.callname()),
        VariableCode::NICKNAME => Some(chara.data_string[VariableCode::NICKNAME.slot_index()].as_deref().unwrap_or("")),
        VariableCode::MASTERNAME => Some(chara.data_string[VariableCode::MASTERNAME.slot_index()].as_deref().unwrap_or("")),
        _ => None,
    }
}

fn read_indexed_var(code: VariableCode, chara: &CharacterData, vars: &VariableData, i: usize) -> Option<ExposedVal> {
    let slot = code.slot_index();
    match (code.is_chara(), code.is_str()) {
        (true, false) => chara.data_integer_array.get(slot).and_then(|v| v.get(i)).copied().map(ExposedVal::Int),
        (true, true) => chara.data_string_array.get(slot).and_then(|v| v.get(i)).map(|s| ExposedVal::Str(s.as_deref().unwrap_or("").to_owned())),
        (false, false) => vars.data_integer_array.get(slot).and_then(|v| v.get(i)).copied().map(ExposedVal::Int),
        (false, true) => vars.data_string_array.get(slot).and_then(|v| v.get(i)).map(|s| ExposedVal::Str(s.as_deref().unwrap_or("").to_owned())),
    }
}

fn read_user_def_var(
    code: VariableCode,
    name: &str,
    ignore_case: bool,
    chara: &CharacterData,
    vars: &VariableData,
) -> Option<ExposedVal> {
    let norm = |s: &str| crate::ident::normalize_key(s, ignore_case);
    match (code, vars.user_def_storage.get(&norm(name))) {
        (VariableCode::GLOBAL, Some(UserDefinedVarStorage::Int1D(v))) => v.first().copied().map(ExposedVal::Int),
        (VariableCode::GLOBALS, Some(UserDefinedVarStorage::Str1D(v))) => {
            v.first().map(|s| ExposedVal::Str(s.as_deref().unwrap_or("").to_owned()))
        }
        (VariableCode::CFLAG | VariableCode::CSTR, _) => vars.user_def_chara_defs.iter()
            .position(|def| norm(&def.name) == norm(name) && def.is_str == code.is_str())
            .and_then(|slot| chara.user_def_vars.get(slot))
            .and_then(|storage| match storage {
                UserDefCharaArray::Int1D(v) => v.first().copied().map(ExposedVal::Int),
                UserDefCharaArray::Str1D(v) => v.first().map(|s| ExposedVal::Str(s.as_deref().unwrap_or("").to_owned())),
                UserDefCharaArray::Int2D(v) => v.get(0, 0).copied().map(ExposedVal::Int),
                UserDefCharaArray::Str2D(v) => v.get(0, 0).map(|s| ExposedVal::Str(s.as_deref().unwrap_or("").to_owned())),
            }),
        _ => None,
    }
}

fn resolve_explicit_index(constant: &ConstantData, code: VariableCode, name: &str) -> Option<usize> {
    constant
        .try_keyword_to_int(code, name, -1)
        .or_else(|| name.parse().ok())
        .and_then(|i| usize::try_from(i).ok())
}

fn collect_wildcard_indexed(
    code: VariableCode,
    constant: &ConstantData,
    chara: &CharacterData,
    vars: &VariableData,
) -> Vec<(Option<usize>, String, ExposedVal)> {
    let mut out = Vec::new();
    if let Some(table) = csv_table_for_var(code) {
        for (i, label) in constant.csv_name_list(table).iter().enumerate() {
            let Some(label) = label.as_deref().filter(|s| !s.is_empty()) else { continue };
            let Some(val) = read_indexed_var(code, chara, vars, i) else { continue };
            let keep = match &val {
                ExposedVal::Str(s) => !s.is_empty(),
                ExposedVal::Int(n) => {
                    if code == VariableCode::BASE {
                        let max_v = chara.data_integer_array.get(VariableCode::MAXBASE.slot_index())
                            .and_then(|v| v.get(i)).copied().unwrap_or(0);
                        max_v > 0 || *n != 0
                    } else {
                        *n != 0
                    }
                }
            };
            if keep {
                out.push((Some(i), label.to_owned(), val));
            }
        }
    }
    if matches!(code, VariableCode::CFLAG | VariableCode::CSTR) {
        for (slot, def) in vars.user_def_chara_defs.iter().enumerate() {
            if def.is_str != code.is_str() { continue; }
            let Some(storage) = chara.user_def_vars.get(slot) else { continue };
            let val = match storage {
                UserDefCharaArray::Int1D(v) => v.first().copied().map(ExposedVal::Int),
                UserDefCharaArray::Str1D(v) => v.first().map(|s| ExposedVal::Str(s.as_deref().unwrap_or("").to_owned())),
                UserDefCharaArray::Int2D(v) => v.get(0, 0).copied().map(ExposedVal::Int),
                UserDefCharaArray::Str2D(v) => v.get(0, 0).map(|s| ExposedVal::Str(s.as_deref().unwrap_or("").to_owned())),
            };
            if let Some(val) = val && match &val {
                ExposedVal::Str(s) => !s.is_empty(),
                ExposedVal::Int(n) => *n != 0,
            } {
                out.push((None, def.name.clone(), val));
            }
        }
    } else if matches!(code, VariableCode::GLOBAL | VariableCode::GLOBALS) {
        for (def_name, storage) in &vars.user_def_storage {
            match (code, storage) {
                (VariableCode::GLOBAL, UserDefinedVarStorage::Int1D(v)) if v.first().copied().unwrap_or(0) != 0 => {
                    out.push((None, def_name.clone(), ExposedVal::Int(v[0])));
                }
                (VariableCode::GLOBALS, UserDefinedVarStorage::Str1D(v))
                    if v.first().and_then(|s| s.as_deref()).is_some_and(|s| !s.is_empty()) =>
                {
                    out.push((None, def_name.clone(), ExposedVal::Str(v[0].clone().unwrap_or_default())));
                }
                _ => {}
            }
        }
    }
    out
}

fn chara_display_name(chara: &CharacterData) -> &str {
    if !chara.callname().is_empty() { chara.callname() } else { chara.name() }
}

fn resolve_relation_target_name(constant: &ConstantData, vars: &VariableData, target_no: i64) -> String {
    if let Some(ch) = vars.characters.iter().find(|c| c.no() == target_no) {
        let name = chara_display_name(ch);
        if !name.is_empty() { return name.to_owned(); }
    }
    if let Some(tmpl) = constant.get_character_template(target_no) {
        let name = tmpl.callname.as_deref().filter(|s| !s.is_empty())
            .or_else(|| tmpl.name.as_deref().filter(|s| !s.is_empty()));
        if let Some(name) = name { return name.to_owned(); }
    }
    format!("No.{target_no}")
}

fn collect_relations(
    name: &str,
    chara_idx: usize,
    chara: &CharacterData,
    constant: &ConstantData,
    vars: &VariableData,
) -> Vec<(i64, String, i64)> {
    let mut out = Vec::new();
    let rel_arr = &chara.data_integer_array[VariableCode::RELATION.slot_index()];
    if name == "*" {
        for (idx, other) in vars.characters.iter().enumerate() {
            if idx == chara_idx { continue; }
            let target_no = other.no();
            let Some(val) = usize::try_from(target_no).ok().and_then(|i| rel_arr.get(i).copied()) else { continue };
            if val != 0 {
                out.push((target_no, resolve_relation_target_name(constant, vars, target_no), val));
            }
        }
    } else if let Some(target_no) = constant
        .try_keyword_to_int(VariableCode::RELATION, name, -1)
        .or_else(|| name.parse::<i64>().ok())
        && let Some(val) = usize::try_from(target_no).ok().and_then(|i| rel_arr.get(i).copied())
    {
        out.push((target_no, resolve_relation_target_name(constant, vars, target_no), val));
    }
    out
}

fn push_brief_pair(brief: &mut String, label: &str, value: &str) {
    let count = brief.chars().count();
    if count >= 800 {
        return;
    }
    let remaining = 800 - count;
    brief.extend(" ".chars().chain(label.chars()).chain("=".chars()).chain(value.chars()).take(remaining));
}

pub fn format_chara_brief(constant: &ConstantData, vars: &VariableData, chara_id: i64) -> String {
    let Some(exposure) = &vars.llm_chara_exposure else { return String::new() };
    let Ok(index) = usize::try_from(chara_id) else { return String::new() };
    let Some(chara) = vars.characters.get(index) else { return String::new() };
    let mut brief: String = chara_display_name(chara).chars().take(800).collect();

    for (table, name) in &exposure.allowed_vars {
        if brief.chars().count() >= 800 {
            break;
        }
        let Some(code) = VariableCode::from_name(table, true) else { continue };
        if matches!(code, VariableCode::NAME | VariableCode::CALLNAME) {
            continue;
        }
        if matches!(code, VariableCode::NICKNAME | VariableCode::MASTERNAME) {
            if let Some(val) = scalar_chara_str(chara, code).filter(|s| !s.is_empty()) {
                let label = if code == VariableCode::NICKNAME { "NICKNAME" } else { "MASTERNAME" };
                push_brief_pair(&mut brief, label, val);
            }
            continue;
        }
        if code == VariableCode::RELATION {
            for (_, target_name, val) in collect_relations(name, index, chara, constant, vars) {
                push_brief_pair(&mut brief, &target_name, &format!("{val}%"));
            }
            continue;
        }
        if name == "*" {
            for (_, label, val) in collect_wildcard_indexed(code, constant, chara, vars) {
                let text = match val { ExposedVal::Int(n) => n.to_string(), ExposedVal::Str(s) => s };
                push_brief_pair(&mut brief, &label, &text);
            }
            continue;
        }
        let val = if let Some(i) = resolve_explicit_index(constant, code, name) {
            read_indexed_var(code, chara, vars, i)
        } else {
            read_user_def_var(code, name, exposure.ignore_case, chara, vars)
        };
        if let Some(val) = val {
            let text = match val { ExposedVal::Int(n) => n.to_string(), ExposedVal::Str(s) => s };
            push_brief_pair(&mut brief, name, &text);
        }
    }
    brief
}

/// Formats exposed CSV character settings, parameters, talents, and relations for LLM prompts.
pub fn format_chara_profile(
    constant: &ConstantData,
    vars: &VariableData,
    chara_id: i64,
    max_chars: usize,
) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let Some(exposure) = &vars.llm_chara_exposure else { return String::new() };
    let Ok(index) = usize::try_from(chara_id) else { return String::new() };
    let Some(chara) = vars.characters.get(index) else { return String::new() };

    let max_chars = max_chars.min(8000);
    let norm = |s: &str| crate::ident::normalize_key(s, exposure.ignore_case);
    let expose_nickname = exposure.allowed_vars.iter().any(|(t, _)| t.eq_ignore_ascii_case("NICKNAME"));
    let expose_mastername = exposure.allowed_vars.iter().any(|(t, _)| t.eq_ignore_ascii_case("MASTERNAME"));
    let has_base_expose = exposure.allowed_vars.iter().any(|(t, _)| t.eq_ignore_ascii_case("BASE"));

    let mut header = match (chara.name(), chara.callname()) {
        (n, c) if !n.is_empty() && !c.is_empty() && n != c => format!("名前: {n}（呼び名: {c}）"),
        (_, c) if !c.is_empty() => format!("名前: {c}"),
        (n, _) if !n.is_empty() => format!("名前: {n}"),
        _ => String::new(),
    };
    if expose_nickname && let Some(nick) = scalar_chara_str(chara, VariableCode::NICKNAME).filter(|s| !s.is_empty()) {
        if !header.is_empty() { header.push_str(" / "); }
        header.push_str(&format!("あだ名: {nick}"));
    }
    if expose_mastername && let Some(master) = scalar_chara_str(chara, VariableCode::MASTERNAME).filter(|s| !s.is_empty()) {
        if !header.is_empty() { header.push_str(" / "); }
        header.push_str(&format!("プレイヤーの呼び方: {master}"));
    }

    let mut seen_settings: HashSet<(VariableCode, String)> = HashSet::new();
    let mut settings: Vec<String> = Vec::new();
    let mut seen_params: HashSet<(VariableCode, String)> = HashSet::new();
    let mut params: Vec<String> = Vec::new();
    let mut paired_base_indices: HashSet<usize> = HashSet::new();
    let mut seen_talents: HashSet<String> = HashSet::new();
    let mut talents: Vec<String> = Vec::new();
    let mut seen_relations: HashSet<i64> = HashSet::new();
    let mut relations: Vec<String> = Vec::new();

    for (table, name) in &exposure.allowed_vars {
        let Some(code) = VariableCode::from_name(table, true) else { continue };
        if matches!(code, VariableCode::NAME | VariableCode::CALLNAME | VariableCode::NICKNAME | VariableCode::MASTERNAME) {
            continue;
        }
        if code == VariableCode::RELATION {
            for (target_no, target_name, val) in collect_relations(name, index, chara, constant, vars) {
                if seen_relations.insert(target_no) {
                    relations.push(format!("{target_name}={val}%"));
                }
            }
            continue;
        }

        let items: Vec<(Option<usize>, String, ExposedVal)> = if name == "*" {
            collect_wildcard_indexed(code, constant, chara, vars)
        } else if let Some(i) = resolve_explicit_index(constant, code, name) {
            let label = csv_table_for_var(code)
                .and_then(|t| constant.csv_name_list(t).get(i).and_then(|s| s.as_deref()))
                .filter(|s| !s.is_empty())
                .unwrap_or(name)
                .to_owned();
            read_indexed_var(code, chara, vars, i).map(|v| vec![(Some(i), label, v)]).unwrap_or_default()
        } else {
            read_user_def_var(code, name, exposure.ignore_case, chara, vars)
                .into_iter().map(|v| (None, name.clone(), v)).collect()
        };

        for (opt_idx, label, val) in items {
            if matches!(code, VariableCode::CSTR | VariableCode::STR | VariableCode::TSTR | VariableCode::SAVESTR | VariableCode::GLOBALS) {
                if let ExposedVal::Str(s) = val && !s.is_empty() && seen_settings.insert((code, norm(&label))) {
                    settings.push(format!("- {label}: {s}"));
                }
            } else if code == VariableCode::TALENT {
                if let ExposedVal::Int(n) = val && n != 0 && seen_talents.insert(norm(&label)) {
                    talents.push(if n == 1 { label } else { format!("{label}({n})") });
                }
            } else if let ExposedVal::Int(n) = val {
                if code == VariableCode::BASE {
                    if let Some(i) = opt_idx {
                        let max_v = chara.data_integer_array.get(VariableCode::MAXBASE.slot_index())
                            .and_then(|v| v.get(i)).copied().unwrap_or(0);
                        paired_base_indices.insert(i);
                        if seen_params.insert((VariableCode::BASE, norm(&label))) {
                            if max_v > 0 {
                                params.push(format!("{label}={n}/{max_v}"));
                            } else {
                                params.push(format!("{label}={n}"));
                            }
                        }
                    } else if seen_params.insert((VariableCode::BASE, norm(&label))) {
                        params.push(format!("{label}={n}"));
                    }
                } else if code == VariableCode::MAXBASE {
                    if opt_idx.is_some_and(|i| paired_base_indices.contains(&i) || (has_base_expose && exposure.allowed_vars.iter().any(|(t, bn)| t.eq_ignore_ascii_case("BASE") && (bn == "*" || resolve_explicit_index(constant, VariableCode::BASE, bn) == Some(i))))) {
                        continue;
                    }
                    if seen_params.insert((VariableCode::MAXBASE, norm(&label))) {
                        params.push(format!("MAX{label}={n}"));
                    }
                } else if seen_params.insert((code, norm(&label))) {
                    params.push(format!("{label}={n}"));
                }
            }
        }
    }

    let mut sections = Vec::new();
    if !header.is_empty() { sections.push(header); }
    if !settings.is_empty() { sections.push(format!("【設定・背景】\n{}", settings.join("\n"))); }
    if !params.is_empty() { sections.push(format!("【パラメーター】\n{}", params.join(", "))); }
    if !talents.is_empty() { sections.push(format!("【素質】\n{}", talents.join("、"))); }
    if !relations.is_empty() { sections.push(format!("【他キャラとの相性】\n{}", relations.join("、"))); }
    sections.join("\n").chars().take(max_chars).collect()
}

pub fn eval(
    id: BuiltinMethodId,
    args: &[Option<Expr>],
    ctx: &mut EvalContext<'_>,
) -> Result<Value, EmueraError> {
    match id {
        BuiltinMethodId::MouseB => Ok(Value::Str(ctx.console.mouse_b())),
        BuiltinMethodId::GetTextBox => Ok(Value::Str(ctx.console.get_text_box())),
        BuiltinMethodId::SetTextBox => {
            let text = arg_str(args, 0, ctx)?;
            ctx.console.set_text_box(&text);
            Ok(Value::Int(1))
        }
        BuiltinMethodId::FlowInput => {
            let default = arg_int(args, 0, ctx)?;
            let mut optional_bool = |i: usize| {
                args.get(i)
                    .and_then(Option::as_ref)
                    .map(|expr| eval_int(expr, ctx).map(|value| value != 0))
                    .transpose()
            };
            let mouse = optional_bool(1)?;
            let can_skip = optional_bool(2)?;
            let force_skip = optional_bool(3)?;
            ctx.console.set_flow_input(default, mouse, can_skip, force_skip);
            Ok(Value::Int(0))
        }
        BuiltinMethodId::FlowInputs => {
            let enable = arg_int(args, 0, ctx)? != 0;
            let default = args.get(1)
                .and_then(Option::as_ref)
                .map(|expr| eval_str(expr, ctx))
                .transpose()?;
            ctx.console.set_flow_inputs(enable, default.as_deref());
            Ok(Value::Int(0))
        }
        BuiltinMethodId::LlmReady => Ok(Value::Int(ctx.console.llm_ready())),
        BuiltinMethodId::LlmImageReady => Ok(Value::Int(ctx.console.comfyui_ready())),
        BuiltinMethodId::LlmLastError => Ok(Value::Str(ctx.console.llm_last_error())),
        BuiltinMethodId::LlmHistoryCount => {
            let thread = arg_str(args, 0, ctx)?;
            Ok(Value::Int(ctx.console.llm_history_count(&thread)))
        }
        BuiltinMethodId::LlmMemCount => {
            let scope = match args.first().and_then(Option::as_ref) {
                Some(expr) => eval_str(expr, ctx)?,
                None => String::new(),
            };
            Ok(Value::Int(ctx.console.llm_mem_count(&scope)))
        }
        BuiltinMethodId::LlmCharaBrief => {
            let chara_id = arg_int(args, 0, ctx)?;
            Ok(Value::Str(format_chara_brief(ctx.constant, &ctx.vars, chara_id)))
        }
        BuiltinMethodId::LlmCharaProfile => {
            let chara_id = arg_int(args, 0, ctx)?;
            let max_chars = match args.get(1).and_then(Option::as_ref) {
                Some(expr) => {
                    let n = eval_int(expr, ctx)?;
                    if n <= 0 { 2400 } else { usize::try_from(n).unwrap_or(8000).min(8000) }
                }
                None => 2400,
            };
            Ok(Value::Str(format_chara_profile(ctx.constant, &ctx.vars, chara_id, max_chars)))
        }
        BuiltinMethodId::LlmJsonInt | BuiltinMethodId::LlmJsonBool => {
            let field = arg_str(args, 0, ctx)?;
            let default = match args.get(1).and_then(Option::as_ref) {
                Some(expr) => eval_int(expr, ctx)?,
                None => 0,
            };
            let value = if id == BuiltinMethodId::LlmJsonInt {
                ctx.console.llm_json_int(&field, default)
            } else {
                ctx.console.llm_json_bool(&field, default)
            };
            Ok(Value::Int(value))
        }
        BuiltinMethodId::LlmJsonStr => {
            let field = arg_str(args, 0, ctx)?;
            let default = match args.get(1).and_then(Option::as_ref) {
                Some(expr) => eval_str(expr, ctx)?,
                None => String::new(),
            };
            Ok(Value::Str(ctx.console.llm_json_str(&field, &default)))
        }
        BuiltinMethodId::LlmEscapeHtml => {
            let text = arg_str(args, 0, ctx)?;
            let escaped = super::string::html_escape(&text);
            Ok(Value::Str(escaped.replace("&apos;", "&#39;")))
        }
        BuiltinMethodId::ChkFont => {
            let font = eval_str(args[0].as_ref().unwrap(), ctx)?;
            Ok(Value::Int(ctx.console.chk_font(&font)))
        }
        BuiltinMethodId::IsSkip => Ok(Value::Int(i64::from(ctx.console.is_skip()))),
        BuiltinMethodId::MouseSkip => {
            ctx.diag.warn(
                "MOUSESKIP関数は非推奨です。MESSKIP関数を使用してください",
                ctx.position.map(emuera_core::PositionRef::to_owned),
                WarningLevel::Warn,
            );
            Ok(Value::Int(i64::from(ctx.console.mouse_skip())))
        }
        BuiltinMethodId::MesSkip => Ok(Value::Int(i64::from(ctx.console.messkip()))),
        BuiltinMethodId::GetColor => Ok(Value::Int(ctx.console.color(ctx.config))),
        BuiltinMethodId::GetDefColor => Ok(Value::Int(ctx.console.def_color(ctx.config))),
        BuiltinMethodId::GetFocusColor => Ok(Value::Int(ctx.console.focus_color(ctx.config))),
        BuiltinMethodId::GetBgColor => Ok(Value::Int(ctx.console.bg_color(ctx.config))),
        BuiltinMethodId::GetDefBgColor => Ok(Value::Int(ctx.console.def_bg_color(ctx.config))),
        BuiltinMethodId::GetStyle => Ok(Value::Int(ctx.console.font_style())),
        BuiltinMethodId::GetFont => Ok(Value::Str(ctx.console.font(ctx.config))),
        BuiltinMethodId::CurrentAlign => Ok(Value::Str(ctx.console.current_align().to_string())),
        BuiltinMethodId::CurrentRedraw => Ok(Value::Int(ctx.console.current_redraw())),
        BuiltinMethodId::LineIsEmpty => Ok(Value::Int(i64::from(ctx.console.line_is_empty()))),
        BuiltinMethodId::GetLineStr => {
            let pat = eval_str(args[0].as_ref().unwrap(), ctx)?;
            if pat.is_empty() {
                return Err(EmueraError::code("GETLINESTR関数の引数が空文字列です"));
            }
            Ok(Value::Str(ctx.console.get_st_bar(&pat, ctx.config)))
        }
        BuiltinMethodId::HtmlGetPrintedStr => {
            let line = match args.first() {
                Some(Some(expr)) => eval_int(expr, ctx)?,
                _ => 0,
            };
            Ok(Value::Str(ctx.console.html_get_printed_str(line)?))
        }
        BuiltinMethodId::HtmlPopPrintingStr => {
            Ok(Value::Str(ctx.console.html_pop_printing_str()?))
        }
        BuiltinMethodId::ClientWidth => Ok(Value::Int(ctx.console.client_width(ctx.config))),
        BuiltinMethodId::ClientHeight => Ok(Value::Int(ctx.console.client_height(ctx.config))),
        BuiltinMethodId::MouseX => Ok(Value::Int(ctx.console.mouse_x())),
        BuiltinMethodId::MouseY => Ok(Value::Int(ctx.console.mouse_y())),
        BuiltinMethodId::IsActive => Ok(Value::Int(i64::from(ctx.console.is_active()))),

        BuiltinMethodId::ChkData => {
            let slot = eval_int(args[0].as_ref().unwrap(), ctx)?;
            let pos = ctx.position.map(emuera_core::PositionRef::to_owned);
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(not_impl_bridge(id, &pos));
            };
            Ok(Value::Int(invoker.chk_data(slot, &mut env)?))
        }
        BuiltinMethodId::ChkCharaData => {
            let name = eval_str(args[0].as_ref().unwrap(), ctx)?;
            let pos = ctx.position.map(emuera_core::PositionRef::to_owned);
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(not_impl_bridge(id, &pos));
            };
            Ok(Value::Int(invoker.chk_chara_data(&name, &mut env)?))
        }
        BuiltinMethodId::FindCharaData => {
            let pattern = match args.first().and_then(|a| a.as_ref()) {
                Some(e) => eval_str(e, ctx)?,
                None => "*".to_string(),
            };
            let pos = ctx.position.map(emuera_core::PositionRef::to_owned);
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(not_impl_bridge(id, &pos));
            };
            Ok(Value::Int(invoker.find_chara_data(&pattern, &mut env)?))
        }

        BuiltinMethodId::GetKey => {
            let vk = eval_int(args[0].as_ref().unwrap(), ctx)?;
            Ok(Value::Int(ctx.console.get_key(vk)))
        }
        BuiltinMethodId::GetKeyTriggered => {
            let vk = eval_int(args[0].as_ref().unwrap(), ctx)?;
            Ok(Value::Int(ctx.console.get_key_triggered(vk)))
        }
        BuiltinMethodId::SetAnimeTimer => {
            let ms = eval_int(args[0].as_ref().unwrap(), ctx)?;
            if ms < i64::from(i32::MIN) || ms > i64::from(i16::MAX) {
                return Err(EmueraError::code(format!(
                    "SETANIMETIMER関数:第1引数に不適切な値({ms})が指定されました"
                )));
            }
            ctx.console.set_anime_timer(ms as i32);
            Ok(Value::Int(1))
        }

        BuiltinMethodId::GGetFont => {
            let gid = arg_int(args, 0, ctx)?;
            Ok(Value::Str(ctx.user_methods.as_deref().map(|u| u.graphics_font_name(gid)).unwrap_or_default()))
        }
        BuiltinMethodId::GGetTextSize => {
            // Width is the return value (RESULT); the height goes to RESULT:1.
            let text = arg_str(args, 0, ctx)?;
            let font = arg_str(args, 1, ctx)?;
            let size = arg_int(args, 2, ctx)?;
            let style = if args.len() > 3 { arg_int(args, 3, ctx)? } else { 0 };
            let pos = ctx.position.map(emuera_core::PositionRef::to_owned);
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(not_impl_bridge(id, &pos));
            };
            let mk = |height| GraphicsCall::GTextSize { text: text.clone(), font: font.clone(), size, style, height };
            let width = invoker.call_graphics(mk(false), &mut env)?;
            let height = invoker.call_graphics(mk(true), &mut env)?;
            ctx.vars.as_mut()?.set_result_x(&[width, height]);
            Ok(Value::Int(width))
        }
        BuiltinMethodId::ExistSound => {
            let file = arg_str(args, 0, ctx)?;
            let exists = crate::methods::reflect::game_relative_path(ctx, &format!("sound/{file}"))
                .is_some_and(|p| p.is_file());
            Ok(Value::Int(i64::from(exists)))
        }
        BuiltinMethodId::SpriteAnimeCreate | BuiltinMethodId::SpriteAnimeAddFrame => {
            // C# reads the sprite name first and gives up (0) on an empty name, on an existing
            // sprite (create) or a missing one / uncreated graphics (add frame) before it
            // evaluates the remaining arguments.
            let pos = ctx.position.map(emuera_core::PositionRef::to_owned);
            let name = arg_str(args, 0, ctx)?;
            if name.is_empty() {
                return Ok(Value::Int(0));
            }
            let mut rest = args.to_vec();
            rest[0] = Some(Expr::Str(name.as_str().into()));
            let sprite_exists = {
                let Some((invoker, mut env)) = ctx.split_user() else {
                    return Err(not_impl_bridge(id, &pos));
                };
                invoker
                    .call_graphics(GraphicsCall::SpriteCreated { name }, &mut env)
                    .map_err(|e| graphics_err(id, e))?
                    != 0
            };
            if !sprite_exists && id == BuiltinMethodId::SpriteAnimeAddFrame {
                // C# `if (img == null && !img.IsCreated)` dereferences the missing sprite.
                return Err(EmueraError::null_reference());
            }
            if sprite_exists != (id == BuiltinMethodId::SpriteAnimeAddFrame) {
                return Ok(Value::Int(0));
            }
            if id == BuiltinMethodId::SpriteAnimeAddFrame {
                let gid = arg_int(args, 1, ctx)?;
                rest[1] = Some(Expr::Int(gid));
                let Some((invoker, mut env)) = ctx.split_user() else {
                    return Err(not_impl_bridge(id, &pos));
                };
                if invoker
                    .call_graphics(GraphicsCall::GCreated { id: gid }, &mut env)
                    .map_err(|e| graphics_err(id, e))?
                    == 0
                {
                    return Ok(Value::Int(0));
                }
            }
            let call = build_graphics_call(id, &rest, ctx)?;
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(not_impl_bridge(id, &pos));
            };
            invoker.call_graphics(call, &mut env).map(Value::Int).map_err(|e| graphics_err(id, e))
        }
        BuiltinMethodId::SpriteMove | BuiltinMethodId::SpriteSetPos => {
            // C# SpriteSetPosMethod returns 0 for a missing sprite before reading the point.
            let pos = ctx.position.map(emuera_core::PositionRef::to_owned);
            let name = arg_str(args, 0, ctx)?;
            let mut rest = args.to_vec();
            rest[0] = Some(Expr::Str(name.as_str().into()));
            let exists = {
                let Some((invoker, mut env)) = ctx.split_user() else {
                    return Err(not_impl_bridge(id, &pos));
                };
                invoker
                    .call_graphics(GraphicsCall::SpriteCreated { name }, &mut env)
                    .map_err(|e| graphics_err(id, e))?
                    != 0
            };
            if !exists {
                return Ok(Value::Int(0));
            }
            let call = build_graphics_call(id, &rest, ctx)?;
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(not_impl_bridge(id, &pos));
            };
            invoker.call_graphics(call, &mut env).map(Value::Int).map_err(|e| graphics_err(id, e))
        }
        BuiltinMethodId::GGetColor | BuiltinMethodId::SpriteGetColor => {
            // C# returns -1 for a missing image/sprite before it reads the point arguments.
            let pos = ctx.position.map(emuera_core::PositionRef::to_owned);
            let mut rest = args.to_vec();
            let probe = if id == BuiltinMethodId::GGetColor {
                let gid = arg_int(args, 0, ctx)?;
                rest[0] = Some(Expr::Int(gid));
                GraphicsCall::GCreated { id: gid }
            } else {
                let name = arg_str(args, 0, ctx)?;
                rest[0] = Some(Expr::Str(name.as_str().into()));
                GraphicsCall::SpriteCreated { name }
            };
            let exists = {
                let Some((invoker, mut env)) = ctx.split_user() else {
                    return Err(not_impl_bridge(id, &pos));
                };
                invoker.call_graphics(probe, &mut env).map_err(|e| graphics_err(id, e))? != 0
            };
            if !exists {
                return Ok(Value::Int(-1));
            }
            let call = build_graphics_call(id, &rest, ctx)?;
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(not_impl_bridge(id, &pos));
            };
            invoker.call_graphics(call, &mut env).map(Value::Int).map_err(|e| graphics_err(id, e))
        }
        BuiltinMethodId::GCreate | BuiltinMethodId::GCreateFromFile | BuiltinMethodId::GLoad
        | BuiltinMethodId::GSave | BuiltinMethodId::GDispose
        | BuiltinMethodId::GFillRectangle | BuiltinMethodId::GDrawSprite | BuiltinMethodId::GSetColor
        | BuiltinMethodId::GDrawG | BuiltinMethodId::GDrawGWithMask | BuiltinMethodId::GSetBrush
        | BuiltinMethodId::GSetFont | BuiltinMethodId::GSetPen | BuiltinMethodId::CbgSetG
        | BuiltinMethodId::CbgSetBMapG => {
            // C# reads the GraphicsID, checks the created state and returns 0 before it
            // evaluates any further argument (GCREATE/GCREATEFROMFILE/GLOAD need an uncreated
            // image, the rest a created one).
            let gid = arg_int(args, 0, ctx)?;
            let pos = ctx.position.map(emuera_core::PositionRef::to_owned);
            let created = {
                let Some((invoker, mut env)) = ctx.split_user() else {
                    return Err(not_impl_bridge(id, &pos));
                };
                invoker
                    .call_graphics(GraphicsCall::GCreated { id: gid }, &mut env)
                    .map_err(|e| graphics_err(id, e))?
                    != 0
            };
            let wants_created =
                !matches!(id, BuiltinMethodId::GCreate | BuiltinMethodId::GCreateFromFile | BuiltinMethodId::GLoad);
            if created != wants_created {
                return Ok(Value::Int(0));
            }
            let mut rest = args.to_vec();
            rest[0] = Some(Expr::Int(gid));
            let call = build_graphics_call(id, &rest, ctx)?;
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(not_impl_bridge(id, &pos));
            };
            invoker.call_graphics(call, &mut env).map(Value::Int).map_err(|e| graphics_err(id, e))
        }
        _ => {
            let call = build_graphics_call(id, args, ctx)?;
            let pos = ctx.position.map(emuera_core::PositionRef::to_owned);
            let Some((invoker, mut env)) = ctx.split_user() else {
                return Err(not_impl_bridge(id, &pos));
            };
            invoker.call_graphics(call, &mut env).map(Value::Int).map_err(|e| graphics_err(id, e))
        }
    }
}

fn not_impl_bridge(id: BuiltinMethodId, position: &Option<ScriptPosition>) -> EmueraError {
    EmueraError::NotImpl {
        message: format!(
            "{}関数は現フェーズでは未実装です(Phase 6/7で実装予定)",
            id.canonical_name()
        ),
        position: position.clone(),
    }
}
