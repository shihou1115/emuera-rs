pub mod arg_builder;
pub mod argument;
pub mod ast;
pub mod dim;
pub mod erb_loader;
pub mod erb_parser;
pub mod eval;
pub mod header;
pub mod ident;
pub mod instruction;
pub mod methods;
pub mod parser;
pub mod program;
pub mod regex_util;
pub mod value;
pub mod var_eval;

pub use arg_builder::build_instruction_arg;
pub use argument::{
    ArrayCopyArg, ArrayRemoveArg, ArrayShiftArg, ArraySortArg, BarArg, BgImageArg, BitOpArg,
    CVarSetArg, CallArg, CallArgValue, ConvertedCallArgs, DtColumnOptionsArg, ForArg,
    FunctionParam, HtmlPrintArg, HtmlTagSplitArg, InputArg, InstructionArg, LlmHistoryAddArg,
    LlmHistoryClearArg, LlmHistoryPopArg, LlmImageArg, LlmMemAddArg, LlmMemClearArg,
    LlmMemDeleteArg, LlmMemSearchArg,
    LlmRequestArg, MatchAllArg, PowerArg, PrintButtonArg, PrintImgArg, PrintVItem, RefArg,
    RefSource, SaveCharaArg, SaveDataArg, SaveVarArg, SetArg, SortCharaArg, SortOrder, SplitArg,
    StrOptIntArg, SwapArg, TInputArg, TWaitArg, TextAlignment, TimesArg, TooltipColorArg,
    VarSetArg, convert_call_args, convert_user_method_args, match_ref_type,
};
pub use ast::{
    Align, CaseExpr, ErdStrArgExpr, Expr, StrFormExpr, StrFormPart, TernaryExpr, TripleSymbolKind,
    UserCallExpr, VarTarget, VariableRef,
};
pub use dim::parse_dim_line;
pub use erb_loader::{ErbLoadOptions, ErbLoader, ErbSourceFile};
pub use erb_parser::{
    ParsedLabel, ParsedLine, SharpDirective, parse_label_line, parse_line, parse_sharp_line,
};
pub use eval::{eval_case_match, eval_expr, eval_int, eval_str, eval_str_form, restructure};
pub use header::{HeaderFileLoader, HeaderLoadResult};
pub use ident::{
    DeclarationDiff, DefinedNameType, IdentifierDictionary, ResolvedVariable, UserMethodParam,
    UserMethodSignature,
};
pub use instruction::{ArgKind, FunctionCode, InstructionFlags, InstructionMeta, PrintKind, PrintProps};
pub use methods::runtime_bridge::{format_chara_brief, format_chara_profile};
pub use methods::id::{BUILTIN_METHODS, BuiltinMethodId, BuiltinMethodMeta};
pub use parser::{
    ArgsEndWith, ParseContext, TermEndWith, make_binary_expr, make_ternary_expr,
    make_unary_after_expr, make_unary_expr, parse_arguments, parse_case_expressions,
    parse_expression, parse_expression_str, parse_integer_expression, parse_str_form_str,
    parse_str_form_word, reduce_variable_argument,
};
pub use program::{
    ErbLoadError, EventLabelBucket, FunctionLabel, GotoLabelData, InstructionExtra, InstructionNode,
    InvalidLineData, LabelCold, LabelId, LazyArg, LineId, LineKind, LogicalLine, Program,
};
pub use value::{
    ColorMatrix, ConsoleQuery, EvalContext, EvalEnv, EvalEnvRef, GraphicsCall,
    HeadlessConsoleQuery, SpriteSizeLookup, UserCallArg,
    UserMethodInvoker, Value, ValueType, VarsRef,
};
pub use var_eval::{set_var_int_at, set_var_str_at, VarIndices, VarLengths};
