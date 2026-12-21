use crate::ast::{Align, CaseExpr, Expr, StrFormExpr, VariableRef};
use crate::ident::UserMethodSignature;
use crate::value::{Value, ValueType};
use emuera_core::{Config, EmueraError, OperatorCode};
use serde::{Deserialize, Serialize};

/// Sort order for `ARRAYSORT` / `SORTCHARA`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SortOrder {
    Ascending,
    Descending,
}

/// Text alignment for `ALIGNMENT` (`LEFT` / `CENTER` / `RIGHT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextAlignment {
    Left,
    Center,
    Right,
}

/// Formal parameter specification parsed from `@FUNC(...)` or `@FUNC[...]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FunctionParam {
    pub var: VariableRef,
    pub default_val: Option<Value>,
    pub is_ref: bool,
    pub ref_dims: u8,
    pub ref_is_chara: bool,
}

impl FunctionParam {
    pub fn value_type(&self) -> ValueType {
        self.var.value_type
    }

    pub fn has_default(&self) -> bool {
        self.default_val.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallArgValue {
    Expr(Expr),
    AutoToStr(Expr),
    DefaultInt(i64),
    DefaultStr(Box<str>),
    RefVar(Box<VariableRef>),
}

/// Bound arguments produced by converting actual call arguments against formal parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertedCallArgs {
    pub values: Box<[CallArgValue]>,
}

/// Item inside `PRINTV` / `PRINTVL` / `PRINTVW` (and `*K`/`*D`/`SINGLE`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintVItem {
    Expr(Expr),
    RawStr(Box<str>),
}

/// Reference source for `REF` vs `REFBYNAME`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefSource {
    Var(VariableRef),
    Name(Expr),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrOptIntArg {
    pub text: Option<Expr>,
    pub int: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrintImgArg {
    pub srcs: Box<[Expr]>,
    pub dims: Box<[Expr]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetArg {
    pub lhs: VariableRef,
    pub op: OperatorCode,
    pub rhs: Box<[Expr]>,
    pub raw_str: Option<StrFormExpr>,
    pub is_array_set: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallArg {
    pub name: Expr,
    pub args: Box<[Option<Expr>]>,
    pub is_form: bool,
    pub converted: Option<ConvertedCallArgs>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrintButtonArg {
    pub text: Expr,
    pub val: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimesArg {
    pub var: VariableRef,
    pub coeff: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarArg {
    pub val: Expr,
    pub max: Expr,
    pub width: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwapArg {
    pub lhs: VariableRef,
    pub rhs: VariableRef,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BitOpArg {
    pub var: VariableRef,
    pub bits: Box<[Expr]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VarSetArg {
    pub var: VariableRef,
    pub val: Option<Expr>,
    pub start: Option<Expr>,
    pub end: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CVarSetArg {
    pub var: VariableRef,
    pub index: Option<Expr>,
    pub val: Option<Expr>,
    pub start: Option<Expr>,
    pub end: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArrayShiftArg {
    pub var: VariableRef,
    pub shift: Expr,
    pub fill: Expr,
    pub start: Option<Expr>,
    pub count: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArrayRemoveArg {
    pub var: VariableRef,
    pub start: Expr,
    pub count: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArraySortArg {
    pub var: VariableRef,
    pub order: SortOrder,
    pub start: Option<Expr>,
    pub count: Option<Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locale: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchAllArg {
    pub var: VariableRef,
    pub index: Option<i64>,
    pub value: Expr,
    pub start: Option<Expr>,
    pub end: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArrayCopyArg {
    pub src: Expr,
    pub dst: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitArg {
    pub src: Expr,
    pub sep: Expr,
    pub dst: VariableRef,
    pub count_var: Option<VariableRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HtmlTagSplitArg {
    pub src: Expr,
    /// `None`: RESULTS, as in Emuera when the second argument is omitted.
    pub dst: Option<VariableRef>,
    pub count_var: Option<VariableRef>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HtmlPrintArg {
    pub html: Expr,
    pub no_newline: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SortCharaArg {
    pub sort_key: Option<(VariableRef, bool)>,
    pub order: SortOrder,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForArg {
    pub var: VariableRef,
    pub start: Expr,
    pub end: Expr,
    pub step: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputArg {
    pub default_val: Option<Expr>,
    pub mouse: Option<Expr>,
    pub can_skip: Option<Expr>,
    pub is_str: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TInputArg {
    pub timeout: Expr,
    pub default_val: Expr,
    pub disp_time: Expr,
    pub timeout_msg: Option<Expr>,
    pub mouse: Option<Expr>,
    pub can_skip: Option<Expr>,
    pub is_str: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TWaitArg {
    pub time: Expr,
    pub force: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TooltipColorArg {
    pub fg: Expr,
    pub bg: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveDataArg {
    pub slot: Expr,
    pub desc: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveCharaArg {
    pub filename: Expr,
    pub desc: Expr,
    pub charas: Box<[Expr]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveVarArg {
    pub filename: Expr,
    pub desc: Expr,
    pub vars: Box<[VariableRef]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RefArg {
    pub dst: VariableRef,
    pub src: RefSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PowerArg {
    pub dst: VariableRef,
    pub base: Expr,
    pub exp: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmRequestArg {
    pub prompt: Expr,
    pub schema: Option<Expr>,
    pub system: Option<Expr>,
    pub max_tokens: Option<Expr>,
    pub profile: Option<Expr>,
    pub thread: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmHistoryAddArg {
    pub thread: Expr,
    pub role: Expr,
    pub text: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmHistoryClearArg {
    pub thread: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmHistoryPopArg {
    pub thread: Expr,
    pub count: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmMemAddArg {
    pub key: Expr,
    pub text: Expr,
    pub importance: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmMemDeleteArg {
    pub key: Expr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmMemClearArg {
    pub scope: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmMemSearchArg {
    pub query: Expr,
    pub top_k: Option<Expr>,
    pub scope: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmImageArg {
    pub prompt: Expr,
    pub gid: Expr,
    pub sprite_name: Option<Expr>,
    pub negative: Option<Expr>,
    pub width: Option<Expr>,
    pub height: Option<Expr>,
    pub seed: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DtColumnOptionsArg {
    pub dt: Expr,
    pub column: Expr,
    pub options: Box<[(DtColumnOption, Expr)]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BgImageArg {
    pub sprite: Expr,
    pub depth: Option<Expr>,
    pub opacity: Option<Expr>,
}

/// Validated / parsed arguments for all built-in ERB instructions (`Argument.cs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InstructionArg {
    Void,
    Int(Expr),
    OptInt(Option<Expr>),
    OptionalVar(Option<Box<VariableRef>>),
    IntVec(Box<[Expr]>),
    Str(Expr),
    OptStr(Option<Expr>),
    StrForm(Box<StrFormExpr>),
    RawStr(Box<str>),
    /// `[str][, int]` (EM+EE `OUTPUTLOG [file][, hideInfo]`, `PLAYSOUND file[, count]`).
    StrOptInt(Box<StrOptIntArg>),
    /// EM+EE `PRINT_IMG src[, srcb[, srcm]][, width, height, ypos]` (`<img>` タグ相当)。
    PrintImg(Box<PrintImgArg>),
    MethodExpr(Expr),
    Set(Box<SetArg>),
    Call(Box<CallArg>),
    Goto {
        label: Box<Expr>,
        is_form: bool,
    },
    CallEvent {
        sub_name: Box<str>,
    },
    PrintV(Box<[PrintVItem]>),
    PrintButton(Box<PrintButtonArg>),
    Times(Box<TimesArg>),
    Bar(Box<BarArg>),
    Swap(Box<SwapArg>),
    BitOp(Box<BitOpArg>),
    VarSet(Box<VarSetArg>),
    CVarSet(Box<CVarSetArg>),
    ArrayShift(Box<ArrayShiftArg>),
    ArrayRemove(Box<ArrayRemoveArg>),
    ArraySort(Box<ArraySortArg>),
    /// Emuera.NET (VVII) MATCHALL: `var(, 要素番号), 値(, 開始, 終了)`。
    MatchAll(Box<MatchAllArg>),
    ArrayCopy(Box<ArrayCopyArg>),
    Split(Box<SplitArg>),
    HtmlTagSplit(Box<HtmlTagSplitArg>),
    HtmlPrint(Box<HtmlPrintArg>),
    SortChara(Box<SortCharaArg>),
    For(Box<ForArg>),
    SelectCase(Expr),
    Case(Box<[CaseExpr]>),
    PrintData(Option<Box<VariableRef>>),
    StrData(Box<VariableRef>),
    Return(Box<[Expr]>),
    ReturnForm(Box<[StrFormExpr]>),
    ReturnF(Option<Expr>),
    Input(Box<InputArg>),
    TInput(Box<TInputArg>),
    TWait(Box<TWaitArg>),
    Color {
        args: Box<[Expr]>,
    },
    ColorByName(Box<str>),
    TooltipColor(Box<TooltipColorArg>),
    SaveData(Box<SaveDataArg>),
    SaveChara(Box<SaveCharaArg>),
    SaveVar(Box<SaveVarArg>),
    Ref(Box<RefArg>),
    Alignment(TextAlignment),
    Power(Box<PowerArg>),
    LlmRequest(Box<LlmRequestArg>),
    LlmHistoryAdd(Box<LlmHistoryAddArg>),
    LlmHistoryClear(Box<LlmHistoryClearArg>),
    LlmHistoryPop(Box<LlmHistoryPopArg>),
    LlmMemAdd(Box<LlmMemAddArg>),
    LlmMemDelete(Box<LlmMemDeleteArg>),
    LlmMemClear(Box<LlmMemClearArg>),
    LlmMemSearch(Box<LlmMemSearchArg>),
    LlmImage(Box<LlmImageArg>),
    DtColumnOptions(Box<DtColumnOptionsArg>),
    BgImage(Box<BgImageArg>),
}

/// Validates passing `arg_var` into a `REF` formal parameter (`ReferenceToken.MatchType`).
pub fn match_ref_type(
    expected_type: ValueType,
    expected_dims: u8,
    expected_is_chara: bool,
    arg_var: &VariableRef,
) -> Result<(), EmueraError> {
    if arg_var.is_calc {
        return Err(EmueraError::code(format!(
            "疑似変数{}は参照型引数に渡せません",
            arg_var.name()
        )));
    }
    if arg_var.is_const {
        return Err(EmueraError::code(format!(
            "定数{}は参照型引数に渡せません",
            arg_var.name()
        )));
    }
    if arg_var.value_type != expected_type {
        return Err(EmueraError::code("型が異なる変数は参照できません"));
    }
    if arg_var.is_chara != expected_is_chara {
        return Err(EmueraError::code(format!(
            "参照型引数と変数{}でキャラクタ変数かどうかが一致しません",
            arg_var.name()
        )));
    }
    if arg_var.dimensions != expected_dims {
        return Err(EmueraError::code("次元数が異なる変数は参照できません"));
    }
    // C# ReferenceToken.MatchType は変数トークン同士しか比較せず、添字は無視して配列全体を参照させる
    // (eraTW: `TRYCALL F(2, iRand:1)` が `#DIM REF pRand` に iRand 全体を渡す)。
    // キャラ変数だけは添字がキャラ番号の束縛に使われるため従来どおり検査する。
    if expected_dims > 0 && expected_is_chara && !arg_var.is_no_arg {
        return Err(EmueraError::code(format!(
            "参照型引数に渡す配列変数{}の引数を指定することはできません",
            arg_var.name()
        )));
    }
    Ok(())
}

/// Validates and converts `CALL`/`JUMP`/`TRY*` arguments (`CalledFunction.ConvertArg`).
pub fn convert_call_args(
    params: &[FunctionParam],
    raw_args: &[Option<Expr>],
    func_name: &str,
    config: &Config,
) -> Result<ConvertedCallArgs, EmueraError> {
    Ok(call_arg_bindings(params, raw_args, func_name, config)?.bind_cloned(raw_args))
}

/// How each formal parameter of a call is bound, as checked by [`call_arg_bindings`].
#[derive(Debug)]
pub struct CallArgBindings(Vec<Binding>);

#[derive(Debug)]
enum Binding {
    RefVar,
    Expr,
    AutoToStr,
    Default(CallArgValue),
}

/// Checks `CALL`/`JUMP`/`TRY*` arguments against `params` without copying them; see
/// [`convert_call_args`].
pub fn call_arg_bindings(
    params: &[FunctionParam],
    raw_args: &[Option<Expr>],
    func_name: &str,
    config: &Config,
) -> Result<CallArgBindings, EmueraError> {
    if raw_args.len() > params.len() {
        if params.is_empty() {
            return Err(EmueraError::code(format!(
                "関数@{func_name}には引数が定義されていませんが、{}個の引数が渡されました",
                raw_args.len()
            )));
        }
        return Err(EmueraError::code(format!(
            "関数@{func_name}に指定された引数が多すぎます({}/{})",
            raw_args.len(),
            params.len()
        )));
    }

    let mut bindings = Vec::with_capacity(params.len());
    for (idx, param) in params.iter().enumerate() {
        let arg_opt = raw_args.get(idx).and_then(|a| a.as_ref());
        let binding = match arg_opt {
            Some(arg_expr) => {
                if param.is_ref {
                    let Expr::Var(arg_var) = arg_expr else {
                        return Err(EmueraError::code(format!(
                            "関数@{func_name}の第{}引数は参照型変数のため変数を指定してください",
                            idx + 1
                        )));
                    };
                    match_ref_type(
                        param.value_type(),
                        param.ref_dims,
                        param.ref_is_chara,
                        arg_var,
                    )
                    .map_err(|e| {
                        EmueraError::code(format!("\"@{func_name}\"の{}番目の引数:{e}", idx + 1))
                    })?;
                    Binding::RefVar
                } else if arg_expr.value_type() == param.value_type() {
                    Binding::Expr
                } else if config.compati_func_arg_auto_convert
                    && param.value_type() == ValueType::Str
                    && arg_expr.value_type() == ValueType::Int
                {
                    Binding::AutoToStr
                } else {
                    return Err(EmueraError::code(format!(
                        "関数@{func_name}の第{}引数の型が一致しません",
                        idx + 1
                    )));
                }
            }
            None => {
                if let Some(def) = &param.default_val {
                    Binding::Default(match def {
                        Value::Int(i) => CallArgValue::DefaultInt(*i),
                        Value::Str(s) => CallArgValue::DefaultStr(s.as_str().into()),
                    })
                } else if !param.is_ref && config.compati_func_arg_optional {
                    Binding::Default(match param.value_type() {
                        ValueType::Int => CallArgValue::DefaultInt(0),
                        ValueType::Str => CallArgValue::DefaultStr(Box::from("")),
                    })
                } else {
                    return Err(EmueraError::code(format!(
                        "関数@{func_name}の第{}引数が省略されています",
                        idx + 1
                    )));
                }
            }
        };
        bindings.push(binding);
    }
    Ok(CallArgBindings(bindings))
}

impl CallArgBindings {
    /// The converted arguments, copying them from `raw_args` (the ones the bindings were checked on).
    pub fn bind_cloned(self, raw_args: &[Option<Expr>]) -> ConvertedCallArgs {
        self.bind(|idx| raw_args.get(idx).and_then(Option::clone))
    }

    /// The converted arguments, moving them out of `raw_args` (the ones the bindings were checked on).
    pub fn bind_moved(self, raw_args: Box<[Option<Expr>]>) -> ConvertedCallArgs {
        let mut raw_args = raw_args.into_vec();
        self.bind(|idx| raw_args.get_mut(idx).and_then(Option::take))
    }

    fn bind(self, mut arg: impl FnMut(usize) -> Option<Expr>) -> ConvertedCallArgs {
        let values = self.0.into_iter().enumerate().map(|(idx, binding)| {
            let checked = |expr: Option<Expr>| expr.expect("argument checked by call_arg_bindings");
            match binding {
                Binding::RefVar => match checked(arg(idx)) {
                    Expr::Var(var) => CallArgValue::RefVar(var),
                    _ => unreachable!("reference argument checked by call_arg_bindings"),
                },
                Binding::Expr => CallArgValue::Expr(checked(arg(idx))),
                Binding::AutoToStr => CallArgValue::AutoToStr(checked(arg(idx))),
                Binding::Default(value) => value,
            }
        });
        ConvertedCallArgs { values: values.collect() }
    }
}

/// Validates expression `#FUNCTION` / `#FUNCTIONS` call arguments against a registered signature
/// and materializes omitted defaults and `CompatiFuncArgAutoConvert` wrappers.
pub fn convert_user_method_args(
    sig: &UserMethodSignature,
    raw_args: &[Option<Expr>],
    func_name: &str,
    config: &Config,
) -> Result<Vec<Expr>, EmueraError> {
    if sig.unchecked_args {
        let mut out = Vec::with_capacity(raw_args.len());
        for (idx, opt) in raw_args.iter().enumerate() {
            let expr = opt.as_ref().ok_or_else(|| {
                EmueraError::code(format!("関数{func_name}の第{}引数が省略されています", idx + 1))
            })?;
            out.push(expr.clone());
        }
        return Ok(out);
    }

    if raw_args.len() > sig.params.len() {
        return Err(EmueraError::code(format!(
            "関数@{func_name}に指定された引数が多すぎます({}/{})",
            raw_args.len(),
            sig.params.len()
        )));
    }

    let mut out = Vec::with_capacity(sig.params.len());
    for (idx, param) in sig.params.iter().enumerate() {
        match raw_args.get(idx).and_then(|a| a.as_ref()) {
            Some(arg_expr) => {
                if param.is_ref {
                    let Expr::Var(arg_var) = arg_expr else {
                        return Err(EmueraError::code(format!(
                            "関数@{func_name}の第{}引数は参照型変数のため変数を指定してください",
                            idx + 1
                        )));
                    };
                    match_ref_type(param.value_type, param.ref_dims, param.ref_is_chara, arg_var)
                        .map_err(|e| {
                            EmueraError::code(format!("\"@{func_name}\"の{}番目の引数:{e}", idx + 1))
                        })?;
                    out.push(arg_expr.clone());
                } else if arg_expr.value_type() == param.value_type {
                    out.push(arg_expr.clone());
                } else if config.compati_func_arg_auto_convert
                    && param.value_type == ValueType::Str
                    && arg_expr.value_type() == ValueType::Int
                {
                    out.push(Expr::StrForm(Box::new(StrFormExpr {
                        literals: Box::new([Box::from(""), Box::from("")]),
                        parts: Box::new([crate::ast::StrFormPart::IntExpr {
                            expr: Box::new(arg_expr.clone()),
                            width: None,
                            align: Align::Right,
                        }]),
                    })));
                } else {
                    return Err(EmueraError::code(format!(
                        "関数@{func_name}の第{}引数の型が一致しません",
                        idx + 1
                    )));
                }
            }
            None => {
                if let Some(def) = &param.default_val {
                    out.push(match def {
                        Value::Int(i) => Expr::Int(*i),
                        Value::Str(s) => Expr::Str(s.as_str().into()),
                    });
                } else if !param.is_ref && config.compati_func_arg_optional {
                    out.push(match param.value_type {
                        ValueType::Int => Expr::Int(0),
                        ValueType::Str => Expr::Str(Box::from("")),
                    });
                } else {
                    return Err(EmueraError::code(format!(
                        "関数@{func_name}の第{}引数が省略されています",
                        idx + 1
                    )));
                }
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DtColumnOption {
    Default,
}
