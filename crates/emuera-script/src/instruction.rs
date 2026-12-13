use serde::{Deserialize, Serialize};

/// Every built-in Emuera ERB instruction (`BuiltInFunctionCode.cs` + `FunctionIdentifier.cs`),
/// plus `Method` (expression method called as a statement) and `Null`.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FunctionCode {
    Null,
    Set,
    Method,

    // Printing instructions
    PRINT,
    PRINTL,
    PRINTW,
    PRINTV,
    PRINTVL,
    PRINTVW,
    PRINTS,
    PRINTSL,
    PRINTSW,
    PRINTFORM,
    PRINTFORML,
    PRINTFORMW,
    PRINTFORMS,
    PRINTFORMSL,
    PRINTFORMSW,
    PRINTK,
    PRINTKL,
    PRINTKW,
    PRINTVK,
    PRINTVKL,
    PRINTVKW,
    PRINTSK,
    PRINTSKL,
    PRINTSKW,
    PRINTFORMK,
    PRINTFORMKL,
    PRINTFORMKW,
    PRINTFORMSK,
    PRINTFORMSKL,
    PRINTFORMSKW,
    PRINTD,
    PRINTDL,
    PRINTDW,
    PRINTVD,
    PRINTVDL,
    PRINTVDW,
    PRINTSD,
    PRINTSDL,
    PRINTSDW,
    PRINTFORMD,
    PRINTFORMDL,
    PRINTFORMDW,
    PRINTFORMSD,
    PRINTFORMSDL,
    PRINTFORMSDW,
    PRINTSINGLE,
    PRINTSINGLEV,
    PRINTSINGLES,
    PRINTSINGLEFORM,
    PRINTSINGLEFORMS,
    PRINTSINGLEK,
    PRINTSINGLEVK,
    PRINTSINGLESK,
    PRINTSINGLEFORMK,
    PRINTSINGLEFORMSK,
    PRINTSINGLED,
    PRINTSINGLEVD,
    PRINTSINGLESD,
    PRINTSINGLEFORMD,
    PRINTSINGLEFORMSD,
    PRINTC,
    PRINTLC,
    PRINTFORMC,
    PRINTFORMLC,
    PRINTCK,
    PRINTLCK,
    PRINTFORMCK,
    PRINTFORMLCK,
    PRINTCD,
    PRINTLCD,
    PRINTFORMCD,
    PRINTFORMLCD,
    PRINTDATA,
    PRINTDATAL,
    PRINTDATAW,
    PRINTDATAK,
    PRINTDATAKL,
    PRINTDATAKW,
    PRINTDATAD,
    PRINTDATADL,
    PRINTDATADW,
    PRINTBUTTON,
    PRINTBUTTONC,
    PRINTBUTTONLC,
    PRINTPLAIN,
    PRINTPLAINFORM,
    PRINT_ABL,
    PRINT_TALENT,
    PRINT_MARK,
    PRINT_EXP,
    PRINT_PALAM,
    PRINT_ITEM,
    PRINT_SHOPITEM,
    DRAWLINE,
    BAR,
    BARL,
    TIMES,
    WAIT,
    INPUT,
    INPUTS,
    TINPUT,
    TINPUTS,
    TONEINPUT,
    TONEINPUTS,
    TWAIT,
    WAITANYKEY,
    FORCEWAIT,
    ONEINPUT,
    ONEINPUTS,
    CLEARLINE,
    REUSELASTLINE,
    AWAIT,
    UPCHECK,
    CUPCHECK,
    ADDCHARA,
    ADDSPCHARA,
    ADDDEFCHARA,
    ADDVOIDCHARA,
    DELCHARA,
    PUTFORM,
    QUIT,
    OUTPUTLOG,
    BEGIN,
    SAVEGAME,
    LOADGAME,
    SAVEDATA,
    LOADDATA,
    DELDATA,
    SAVEGLOBAL,
    LOADGLOBAL,
    RESETDATA,
    RESETGLOBAL,
    SIF,
    IF,
    ELSE,
    ELSEIF,
    ENDIF,
    SELECTCASE,
    CASE,
    CASEELSE,
    ENDSELECT,
    REPEAT,
    REND,
    FOR,
    NEXT,
    WHILE,
    WEND,
    DO,
    LOOP,
    CONTINUE,
    BREAK,
    RETURN,
    RETURNFORM,
    RETURNF,
    STRLEN,
    STRLENFORM,
    STRLENU,
    STRLENFORMU,
    SWAPCHARA,
    COPYCHARA,
    ADDCOPYCHARA,
    SPLIT,
    SETCOLOR,
    SETCOLORBYNAME,
    RESETCOLOR,
    SETBGCOLOR,
    SETBGCOLORBYNAME,
    RESETBGCOLOR,
    FONTBOLD,
    FONTITALIC,
    FONTREGULAR,
    SORTCHARA,
    FONTSTYLE,
    ALIGNMENT,
    CUSTOMDRAWLINE,
    DRAWLINEFORM,
    CLEARTEXTBOX,
    SETFONT,
    SWAP,
    RANDOMIZE,
    DUMPRAND,
    INITRAND,
    REDRAW,
    CALLTRAIN,
    STOPCALLTRAIN,
    DOTRAIN,
    DATA,
    DATAFORM,
    ENDDATA,
    DATALIST,
    ENDLIST,
    STRDATA,
    SETBIT,
    CLEARBIT,
    INVERTBIT,
    DELALLCHARA,
    PICKUPCHARA,
    VARSET,
    CVARSET,
    RESET_STAIN,
    FORCEKANA,
    SKIPDISP,
    NOSKIP,
    ENDNOSKIP,
    ARRAYSHIFT,
    ARRAYREMOVE,
    ARRAYSORT,
    ARRAYCOPY,
    /// Emuera.NET (VVII): 言語の照合順で並べ替える ARRAYSORT。
    ARRAYSORTLOCALE,
    /// Emuera.NET (VVII): 一致する添字をすべて RESULT に書き出す。
    MATCHALL,
    JUMP,
    CALL,
    TRYJUMP,
    TRYCALL,
    JUMPFORM,
    CALLFORM,
    TRYJUMPFORM,
    TRYCALLFORM,
    TRYCJUMP,
    TRYCCALL,
    TRYCJUMPFORM,
    TRYCCALLFORM,
    CALLEVENT,
    CALLF,
    CALLFORMF,
    RESTART,
    // EM+EE Phase 2
    QUIT_AND_RESTART,
    FORCE_QUIT,
    FORCE_QUIT_AND_RESTART,
    FORCE_BEGIN,
    TRYCALLF,
    TRYCALLFORMF,
    VARI,
    VARS,
    UPDATECHECK,
    CALLSHARP,
    // EM+EE Phase 5
    PLAYSOUND,
    STOPSOUND,
    PLAYBGM,
    STOPBGM,
    SETSOUNDVOLUME,
    SETBGMVOLUME,
    BITMAP_CACHE_ENABLE,
    GOTO,
    TRYGOTO,
    GOTOFORM,
    TRYGOTOFORM,
    TRYCGOTO,
    TRYCGOTOFORM,
    CATCH,
    ENDCATCH,
    TRYCALLLIST,
    TRYJUMPLIST,
    TRYGOTOLIST,
    FUNC,
    ENDFUNC,
    DEBUGPRINT,
    DEBUGPRINTL,
    DEBUGPRINTFORM,
    DEBUGPRINTFORML,
    DEBUGCLEAR,
    ASSERT,
    THROW,
    SAVEVAR,
    LOADVAR,
    SAVECHARA,
    LOADCHARA,
    REF,
    REFBYNAME,
    HTML_PRINT,
    HTML_TAGSPLIT,
    PRINT_IMG,
    PRINT_RECT,
    PRINT_SPACE,
    TOOLTIP_SETCOLOR,
    TOOLTIP_SETDELAY,
    TOOLTIP_SETDURATION,
    INPUTMOUSEKEY,
    VARSIZE,
    GETTIME,
    POWER,
    PRINTCPERLINE,
    SAVENOS,
    ENCODETOUNI,
    LLM_CHAT,
    LLM_STREAM,
    LLM_JSON,
    LLM_CANCEL,
    LLM_MEM_ADD,
    LLM_MEM_SEARCH,
    LLM_HISTORY_ADD,
    LLM_HISTORY_CLEAR,
    LLM_HISTORY_POP,
    LLM_IMAGE,
    DT_COLUMN_OPTIONS,
    PRINTN,
    PRINTVN,
    PRINTSN,
    PRINTFORMN,
    PRINTFORMSN,
    INPUTANY,
    BINPUT,
    BINPUTS,
    ONEBINPUT,
    ONEBINPUTS,
    SKIPLOG,
    HTML_PRINT_ISLAND,
    HTML_PRINT_ISLAND_CLEAR,
    TOOLTIP_SETFONT,
    TOOLTIP_SETFONTSIZE,
    TOOLTIP_CUSTOM,
    TOOLTIP_FORMAT,
    TOOLTIP_IMG,
    SETBGIMAGE,
    REMOVEBGIMAGE,
    CLEARBGIMAGE,
}

/// Flag bitmask mirroring `FunctionIdentifier.cs` traits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InstructionFlags(u32);

impl InstructionFlags {
    pub const NONE: Self = Self(0);
    pub const METHOD_SAFE: Self = Self(1 << 0);
    pub const FLOW_CONTROL: Self = Self(1 << 1);
    pub const PARTIAL: Self = Self(1 << 2);
    pub const SIF_FORBIDDEN: Self = Self(1 << 3);
    pub const DEBUG_FUNC: Self = Self(1 << 4);
    pub const FORCE_SETARG: Self = Self(1 << 5);
    pub const EXTENDED: Self = Self(1 << 6);

    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }
}

/// Argument grammar category matching `FunctionArgType.cs` + `ArgumentBuilder.cs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArgKind {
    Void,
    IntExpression,
    IntExpressionNullable,
    IntAny,
    StrExpression,
    StrExpressionNullable,
    StrRaw,
    FormStr,
    FormStrNullable,
    SelectCase,
    Case,
    SpForNext,
    SpPrintV,
    SpPrintButton,
    SpColor,
    SpColorByName,
    SpTooltipColor,
    SpGetInt,
    SpTimes,
    SpBar,
    SpSwap,
    SpBit,
    SpVarSet,
    SpCVarSet,
    SpArrayShift,
    SpArrayRemove,
    SpArraySort,
    SpArraySortLocale,
    SpMatchAll,
    SpArrayCopy,
    SpSplit,
    SpHtmlTagSplit,
    SpHtmlPrint,
    SpSortChara,
    SpPrintData,
    SpStrData,
    SpReturn,
    SpReturnForm,
    SpReturnF,
    SpCall,
    SpCallForm,
    SpJump,
    SpJumpForm,
    SpGoto,
    SpGotoForm,
    SpCallF,
    SpCallFormF,
    SpCallEvent,
    SpFunc,
    SpInput,
    SpInputS,
    SpTInput,
    SpTInputS,
    SpTWait,
    SpSaveData,
    SpSaveChara,
    SpSaveVar,
    SpRef,
    SpRefByName,
    SpAlignment,
    SpPrintRect,
    /// EM+EE 拡張 `PRINT_IMG` (文字列 1～3 個 + 整数 0～3 個)。
    SpPrintImg,
    SpVarSize,
    SpPower,
    SpSet,
    SpMethod,
    /// EM+EE `OUTPUTLOG [file][, hideInfo]`.
    SpOutputLog,
    SpLlm,
    SpDtColumnOptions,
    SpSetBgImage,
    SpRemoveBgImage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstructionMeta {
    pub code: FunctionCode,
    pub canonical_name: &'static str,
    pub flags: InstructionFlags,
    pub arg_kind: ArgKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintKind {
    Normal,
    Plain,
    Single,
    ColumnRight,
    ColumnLeft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrintProps {
    pub dynamic_form: bool,
    pub kana: bool,
    pub default_color: bool,
    pub kind: PrintKind,
    pub newline: bool,
    pub wait: bool,
}

impl FunctionCode {

    pub const fn print_props(self) -> Option<PrintProps> {
        use FunctionCode::*;
        let (dynamic_form, kana, default_color, kind, newline, wait) = match self {
            PRINT | PRINTV | PRINTS | PRINTFORM => {
                (false, false, false, PrintKind::Normal, false, false)
            }
            PRINTL | PRINTVL | PRINTSL | PRINTFORML => {
                (false, false, false, PrintKind::Normal, true, false)
            }
            PRINTW | PRINTVW | PRINTSW | PRINTFORMW => {
                (false, false, false, PrintKind::Normal, true, true)
            }
            PRINTFORMS => {
                (true, false, false, PrintKind::Normal, false, false)
            }
            PRINTFORMSL => {
                (true, false, false, PrintKind::Normal, true, false)
            }
            PRINTFORMSW => {
                (true, false, false, PrintKind::Normal, true, true)
            }
            PRINTK | PRINTVK | PRINTSK | PRINTFORMK => {
                (false, true, false, PrintKind::Normal, false, false)
            }
            PRINTKL | PRINTVKL | PRINTSKL | PRINTFORMKL => {
                (false, true, false, PrintKind::Normal, true, false)
            }
            PRINTKW | PRINTVKW | PRINTSKW | PRINTFORMKW => {
                (false, true, false, PrintKind::Normal, true, true)
            }
            PRINTFORMSK => {
                (true, true, false, PrintKind::Normal, false, false)
            }
            PRINTFORMSKL => {
                (true, true, false, PrintKind::Normal, true, false)
            }
            PRINTFORMSKW => {
                (true, true, false, PrintKind::Normal, true, true)
            }
            PRINTD | PRINTVD | PRINTSD | PRINTFORMD => {
                (false, false, true, PrintKind::Normal, false, false)
            }
            PRINTDL | PRINTVDL | PRINTSDL | PRINTFORMDL => {
                (false, false, true, PrintKind::Normal, true, false)
            }
            PRINTDW | PRINTVDW | PRINTSDW | PRINTFORMDW => {
                (false, false, true, PrintKind::Normal, true, true)
            }
            PRINTFORMSD => {
                (true, false, true, PrintKind::Normal, false, false)
            }
            PRINTFORMSDL => {
                (true, false, true, PrintKind::Normal, true, false)
            }
            PRINTFORMSDW => {
                (true, false, true, PrintKind::Normal, true, true)
            }
            PRINTSINGLE | PRINTSINGLEV | PRINTSINGLES | PRINTSINGLEFORM => {
                (false, false, false, PrintKind::Single, false, false)
            }
            PRINTSINGLEFORMS => {
                (true, false, false, PrintKind::Single, false, false)
            }
            PRINTSINGLEK | PRINTSINGLEVK | PRINTSINGLESK | PRINTSINGLEFORMK => {
                (false, true, false, PrintKind::Single, false, false)
            }
            PRINTSINGLEFORMSK => {
                (true, true, false, PrintKind::Single, false, false)
            }
            PRINTSINGLED | PRINTSINGLEVD | PRINTSINGLESD | PRINTSINGLEFORMD => {
                (false, false, true, PrintKind::Single, false, false)
            }
            PRINTSINGLEFORMSD => {
                (true, false, true, PrintKind::Single, false, false)
            }
            PRINTC | PRINTFORMC => {
                (false, false, false, PrintKind::ColumnRight, false, false)
            }
            PRINTLC | PRINTFORMLC => {
                (false, false, false, PrintKind::ColumnLeft, false, false)
            }
            PRINTCK | PRINTFORMCK => {
                (false, true, false, PrintKind::ColumnRight, false, false)
            }
            PRINTLCK | PRINTFORMLCK => {
                (false, true, false, PrintKind::ColumnLeft, false, false)
            }
            PRINTCD | PRINTFORMCD => {
                (false, false, true, PrintKind::ColumnRight, false, false)
            }
            PRINTLCD | PRINTFORMLCD => {
                (false, false, true, PrintKind::ColumnLeft, false, false)
            }
            PRINTPLAIN | PRINTPLAINFORM => {
                (false, false, false, PrintKind::Plain, false, false)
            }
            _ => return None,
        };
        Some(PrintProps { dynamic_form, kana, default_color, kind, newline, wait })
    }

    pub(crate) const LLM_OPT_IN_CODES: [Self; 10] = [
        Self::LLM_CHAT,
        Self::LLM_STREAM,
        Self::LLM_JSON,
        Self::LLM_CANCEL,
        Self::LLM_MEM_ADD,
        Self::LLM_MEM_SEARCH,
        Self::LLM_HISTORY_ADD,
        Self::LLM_HISTORY_CLEAR,
        Self::LLM_HISTORY_POP,
        Self::LLM_IMAGE,
    ];

    pub fn is_llm_opt_in(self) -> bool {
        Self::LLM_OPT_IN_CODES.contains(&self)
    }

    pub fn lookup(name_upper: &str) -> Option<Self> {
        lookup_instruction(name_upper)
    }

    /// Arguments resolved against other labels when the program is linked (they cannot be
    /// rebuilt from their text afterwards).
    pub(crate) fn is_link_checked(self) -> bool {
        matches!(
            self,
            Self::GOTO
                | Self::TRYGOTO
                | Self::TRYCGOTO
                | Self::RETURNF
                | Self::CALLEVENT
                | Self::CALL
                | Self::JUMP
                | Self::TRYCALL
                | Self::TRYJUMP
                | Self::TRYCCALL
                | Self::TRYCJUMP
                | Self::CALLF
                | Self::TRYCALLF
                | Self::FUNC
        )
    }

    /// Declaration index, the inverse of [`Self::from_index`].
    pub(crate) fn index(self) -> u16 {
        self as u16
    }

    /// The code declared at `index`, if any (the table is built once from the serde variant indices).
    pub(crate) fn from_index(index: u16) -> Option<Self> {
        static ALL: std::sync::LazyLock<Box<[FunctionCode]>> = std::sync::LazyLock::new(|| {
            use serde::de::IntoDeserializer;
            (0u32..)
                .map_while(|i| {
                    let de: serde::de::value::U32Deserializer<serde::de::value::Error> =
                        i.into_deserializer();
                    FunctionCode::deserialize(de).ok()
                })
                .collect()
        });
        ALL.get(usize::from(index)).copied()
    }

    pub fn meta(self) -> InstructionMeta {
        instruction_meta(self)
    }

    pub fn canonical_name(self) -> &'static str {
        self.meta().canonical_name
    }

    pub fn flags(self) -> InstructionFlags {
        self.meta().flags
    }

    pub fn arg_kind(self) -> ArgKind {
        self.meta().arg_kind
    }

    pub fn is_method_safe(self) -> bool {
        self.flags().contains(InstructionFlags::METHOD_SAFE)
    }

    pub fn is_flow_control(self) -> bool {
        self.flags().contains(InstructionFlags::FLOW_CONTROL)
    }

    pub fn is_wait_input(self) -> bool {
        matches!(
            self,
            Self::WAIT
                | Self::INPUT
                | Self::INPUTS
                | Self::INPUTANY
                | Self::BINPUT
                | Self::BINPUTS
                | Self::ONEBINPUT
                | Self::ONEBINPUTS
                | Self::TINPUT
                | Self::TINPUTS
                | Self::TONEINPUT
                | Self::TONEINPUTS
                | Self::TWAIT
                | Self::WAITANYKEY
                | Self::FORCEWAIT
                | Self::ONEINPUT
                | Self::ONEINPUTS
                | Self::AWAIT
                | Self::INPUTMOUSEKEY
        )
    }

    pub fn is_partial(self) -> bool {
        self.flags().contains(InstructionFlags::PARTIAL)
    }

    pub fn is_sif_forbidden(self) -> bool {
        self.flags().contains(InstructionFlags::SIF_FORBIDDEN)
    }

    pub fn is_debug(self) -> bool {
        self.flags().contains(InstructionFlags::DEBUG_FUNC)
    }

    pub fn is_force_set_arg(self) -> bool {
        self.flags().contains(InstructionFlags::FORCE_SETARG)
    }

    pub fn is_print_data(self) -> bool {
        matches!(
            self,
            Self::PRINTDATA
                | Self::PRINTDATAL
                | Self::PRINTDATAW
                | Self::PRINTDATAK
                | Self::PRINTDATAKL
                | Self::PRINTDATAKW
                | Self::PRINTDATAD
                | Self::PRINTDATADL
                | Self::PRINTDATADW
        )
    }

    pub fn is_data_container(self) -> bool {
        self.is_print_data() || self == Self::STRDATA
    }

    pub fn is_try_c(self) -> bool {
        matches!(
            self,
            Self::TRYCCALL
                | Self::TRYCJUMP
                | Self::TRYCGOTO
                | Self::TRYCCALLFORM
                | Self::TRYCJUMPFORM
                | Self::TRYCGOTOFORM
        )
    }

    pub fn is_try_list(self) -> bool {
        matches!(
            self,
            Self::TRYCALLLIST | Self::TRYJUMPLIST | Self::TRYGOTOLIST
        )
    }

    pub fn is_try(self) -> bool {
        matches!(
            self,
            Self::TRYCALL
                | Self::TRYJUMP
                | Self::TRYGOTO
                | Self::TRYCALLFORM
                | Self::TRYJUMPFORM
                | Self::TRYGOTOFORM
                | Self::TRYCCALL
                | Self::TRYCJUMP
                | Self::TRYCGOTO
                | Self::TRYCCALLFORM
                | Self::TRYCJUMPFORM
                | Self::TRYCGOTOFORM
                | Self::TRYCALLLIST
                | Self::TRYJUMPLIST
                | Self::TRYGOTOLIST
                | Self::TRYCALLF
                | Self::TRYCALLFORMF
        )
    }

    pub fn is_jump_or_call(self) -> bool {
        matches!(
            self,
            Self::CALL
                | Self::JUMP
                | Self::TRYCALL
                | Self::TRYJUMP
                | Self::CALLFORM
                | Self::JUMPFORM
                | Self::TRYCALLFORM
                | Self::TRYJUMPFORM
                | Self::TRYCCALL
                | Self::TRYCJUMP
                | Self::TRYCCALLFORM
                | Self::TRYCJUMPFORM
                | Self::CALLF
                | Self::CALLFORMF
                | Self::TRYCALLF
                | Self::TRYCALLFORMF
                | Self::CALLEVENT
        )
    }

    pub const fn uses_jump_label(self) -> bool {
        matches!(
            self,
            Self::CALL
                | Self::JUMP
                | Self::TRYCALL
                | Self::TRYJUMP
                | Self::TRYCCALL
                | Self::TRYCJUMP
                | Self::CALLF
                | Self::TRYCALLF
                | Self::FUNC
        )
    }

    pub fn is_block_opener(self) -> bool {
        matches!(
            self,
            Self::IF
                | Self::SELECTCASE
                | Self::REPEAT
                | Self::FOR
                | Self::WHILE
                | Self::DO
                | Self::NOSKIP
                | Self::DATALIST
                | Self::TRYCCALL
                | Self::TRYCJUMP
                | Self::TRYCGOTO
                | Self::TRYCCALLFORM
                | Self::TRYCJUMPFORM
                | Self::TRYCGOTOFORM
                | Self::TRYCALLLIST
                | Self::TRYJUMPLIST
                | Self::TRYGOTOLIST
        ) || self.is_data_container()
    }
}

pub fn lookup_instruction(name_upper: &str) -> Option<FunctionCode> {
    Some(match name_upper {
        "SET" => FunctionCode::Set,
        "PRINT" => FunctionCode::PRINT,
        "PRINTL" => FunctionCode::PRINTL,
        "PRINTW" => FunctionCode::PRINTW,
        "PRINTV" => FunctionCode::PRINTV,
        "PRINTVL" => FunctionCode::PRINTVL,
        "PRINTVW" => FunctionCode::PRINTVW,
        "PRINTS" => FunctionCode::PRINTS,
        "PRINTSL" => FunctionCode::PRINTSL,
        "PRINTSW" => FunctionCode::PRINTSW,
        "PRINTFORM" => FunctionCode::PRINTFORM,
        "PRINTFORML" => FunctionCode::PRINTFORML,
        "PRINTFORMW" => FunctionCode::PRINTFORMW,
        "PRINTN" => FunctionCode::PRINTN,
        "PRINTVN" => FunctionCode::PRINTVN,
        "PRINTSN" => FunctionCode::PRINTSN,
        "PRINTFORMN" => FunctionCode::PRINTFORMN,
        "PRINTFORMSN" => FunctionCode::PRINTFORMSN,
        "INPUTANY" => FunctionCode::INPUTANY,
        "BINPUT" => FunctionCode::BINPUT,
        "BINPUTS" => FunctionCode::BINPUTS,
        "ONEBINPUT" => FunctionCode::ONEBINPUT,
        "ONEBINPUTS" => FunctionCode::ONEBINPUTS,
        "SKIPLOG" => FunctionCode::SKIPLOG,
        "HTML_PRINT_ISLAND" => FunctionCode::HTML_PRINT_ISLAND,
        "HTML_PRINT_ISLAND_CLEAR" => FunctionCode::HTML_PRINT_ISLAND_CLEAR,
        "TOOLTIP_SETFONT" => FunctionCode::TOOLTIP_SETFONT,
        "TOOLTIP_SETFONTSIZE" => FunctionCode::TOOLTIP_SETFONTSIZE,
        "TOOLTIP_CUSTOM" => FunctionCode::TOOLTIP_CUSTOM,
        "TOOLTIP_FORMAT" => FunctionCode::TOOLTIP_FORMAT,
        "TOOLTIP_IMG" => FunctionCode::TOOLTIP_IMG,
        "SETBGIMAGE" => FunctionCode::SETBGIMAGE,
        "REMOVEBGIMAGE" => FunctionCode::REMOVEBGIMAGE,
        "CLEARBGIMAGE" => FunctionCode::CLEARBGIMAGE,
        "PRINTFORMS" => FunctionCode::PRINTFORMS,
        "PRINTFORMSL" => FunctionCode::PRINTFORMSL,
        "PRINTFORMSW" => FunctionCode::PRINTFORMSW,
        "PRINTK" => FunctionCode::PRINTK,
        "PRINTKL" => FunctionCode::PRINTKL,
        "PRINTKW" => FunctionCode::PRINTKW,
        "PRINTVK" => FunctionCode::PRINTVK,
        "PRINTVKL" => FunctionCode::PRINTVKL,
        "PRINTVKW" => FunctionCode::PRINTVKW,
        "PRINTSK" => FunctionCode::PRINTSK,
        "PRINTSKL" => FunctionCode::PRINTSKL,
        "PRINTSKW" => FunctionCode::PRINTSKW,
        "PRINTFORMK" => FunctionCode::PRINTFORMK,
        "PRINTFORMKL" => FunctionCode::PRINTFORMKL,
        "PRINTFORMKW" => FunctionCode::PRINTFORMKW,
        "PRINTFORMSK" => FunctionCode::PRINTFORMSK,
        "PRINTFORMSKL" => FunctionCode::PRINTFORMSKL,
        "PRINTFORMSKW" => FunctionCode::PRINTFORMSKW,
        "PRINTD" => FunctionCode::PRINTD,
        "PRINTDL" => FunctionCode::PRINTDL,
        "PRINTDW" => FunctionCode::PRINTDW,
        "PRINTVD" => FunctionCode::PRINTVD,
        "PRINTVDL" => FunctionCode::PRINTVDL,
        "PRINTVDW" => FunctionCode::PRINTVDW,
        "PRINTSD" => FunctionCode::PRINTSD,
        "PRINTSDL" => FunctionCode::PRINTSDL,
        "PRINTSDW" => FunctionCode::PRINTSDW,
        "PRINTFORMD" => FunctionCode::PRINTFORMD,
        "PRINTFORMDL" => FunctionCode::PRINTFORMDL,
        "PRINTFORMDW" => FunctionCode::PRINTFORMDW,
        "PRINTFORMSD" => FunctionCode::PRINTFORMSD,
        "PRINTFORMSDL" => FunctionCode::PRINTFORMSDL,
        "PRINTFORMSDW" => FunctionCode::PRINTFORMSDW,
        "PRINTSINGLE" => FunctionCode::PRINTSINGLE,
        "PRINTSINGLEV" => FunctionCode::PRINTSINGLEV,
        "PRINTSINGLES" => FunctionCode::PRINTSINGLES,
        "PRINTSINGLEFORM" => FunctionCode::PRINTSINGLEFORM,
        "PRINTSINGLEFORMS" => FunctionCode::PRINTSINGLEFORMS,
        "PRINTSINGLEK" => FunctionCode::PRINTSINGLEK,
        "PRINTSINGLEVK" => FunctionCode::PRINTSINGLEVK,
        "PRINTSINGLESK" => FunctionCode::PRINTSINGLESK,
        "PRINTSINGLEFORMK" => FunctionCode::PRINTSINGLEFORMK,
        "PRINTSINGLEFORMSK" => FunctionCode::PRINTSINGLEFORMSK,
        "PRINTSINGLED" => FunctionCode::PRINTSINGLED,
        "PRINTSINGLEVD" => FunctionCode::PRINTSINGLEVD,
        "PRINTSINGLESD" => FunctionCode::PRINTSINGLESD,
        "PRINTSINGLEFORMD" => FunctionCode::PRINTSINGLEFORMD,
        "PRINTSINGLEFORMSD" => FunctionCode::PRINTSINGLEFORMSD,
        "PRINTC" => FunctionCode::PRINTC,
        "PRINTLC" => FunctionCode::PRINTLC,
        "PRINTFORMC" => FunctionCode::PRINTFORMC,
        "PRINTFORMLC" => FunctionCode::PRINTFORMLC,
        "PRINTCK" => FunctionCode::PRINTCK,
        "PRINTLCK" => FunctionCode::PRINTLCK,
        "PRINTFORMCK" => FunctionCode::PRINTFORMCK,
        "PRINTFORMLCK" => FunctionCode::PRINTFORMLCK,
        "PRINTCD" => FunctionCode::PRINTCD,
        "PRINTLCD" => FunctionCode::PRINTLCD,
        "PRINTFORMCD" => FunctionCode::PRINTFORMCD,
        "PRINTFORMLCD" => FunctionCode::PRINTFORMLCD,
        "PRINTDATA" => FunctionCode::PRINTDATA,
        "PRINTDATAL" => FunctionCode::PRINTDATAL,
        "PRINTDATAW" => FunctionCode::PRINTDATAW,
        "PRINTDATAK" => FunctionCode::PRINTDATAK,
        "PRINTDATAKL" => FunctionCode::PRINTDATAKL,
        "PRINTDATAKW" => FunctionCode::PRINTDATAKW,
        "PRINTDATAD" => FunctionCode::PRINTDATAD,
        "PRINTDATADL" => FunctionCode::PRINTDATADL,
        "PRINTDATADW" => FunctionCode::PRINTDATADW,
        "PRINTBUTTON" => FunctionCode::PRINTBUTTON,
        "PRINTBUTTONC" => FunctionCode::PRINTBUTTONC,
        "PRINTBUTTONLC" => FunctionCode::PRINTBUTTONLC,
        "PRINTPLAIN" => FunctionCode::PRINTPLAIN,
        "PRINTPLAINFORM" => FunctionCode::PRINTPLAINFORM,
        "PRINT_ABL" => FunctionCode::PRINT_ABL,
        "PRINT_TALENT" => FunctionCode::PRINT_TALENT,
        "PRINT_MARK" => FunctionCode::PRINT_MARK,
        "PRINT_EXP" => FunctionCode::PRINT_EXP,
        "PRINT_PALAM" => FunctionCode::PRINT_PALAM,
        "PRINT_ITEM" => FunctionCode::PRINT_ITEM,
        "PRINT_SHOPITEM" => FunctionCode::PRINT_SHOPITEM,
        "DRAWLINE" => FunctionCode::DRAWLINE,
        "BAR" => FunctionCode::BAR,
        "BARL" => FunctionCode::BARL,
        "TIMES" => FunctionCode::TIMES,
        "WAIT" => FunctionCode::WAIT,
        "INPUT" => FunctionCode::INPUT,
        "INPUTS" => FunctionCode::INPUTS,
        "TINPUT" => FunctionCode::TINPUT,
        "TINPUTS" => FunctionCode::TINPUTS,
        "TONEINPUT" => FunctionCode::TONEINPUT,
        "TONEINPUTS" => FunctionCode::TONEINPUTS,
        "TWAIT" => FunctionCode::TWAIT,
        "WAITANYKEY" => FunctionCode::WAITANYKEY,
        "FORCEWAIT" => FunctionCode::FORCEWAIT,
        "ONEINPUT" => FunctionCode::ONEINPUT,
        "ONEINPUTS" => FunctionCode::ONEINPUTS,
        "CLEARLINE" => FunctionCode::CLEARLINE,
        "REUSELASTLINE" => FunctionCode::REUSELASTLINE,
        "AWAIT" => FunctionCode::AWAIT,
        "UPCHECK" => FunctionCode::UPCHECK,
        "CUPCHECK" => FunctionCode::CUPCHECK,
        "ADDCHARA" => FunctionCode::ADDCHARA,
        "ADDSPCHARA" => FunctionCode::ADDSPCHARA,
        "ADDDEFCHARA" => FunctionCode::ADDDEFCHARA,
        "ADDVOIDCHARA" => FunctionCode::ADDVOIDCHARA,
        "DELCHARA" => FunctionCode::DELCHARA,
        "PUTFORM" => FunctionCode::PUTFORM,
        "QUIT" => FunctionCode::QUIT,
        "OUTPUTLOG" => FunctionCode::OUTPUTLOG,
        "BEGIN" => FunctionCode::BEGIN,
        "SAVEGAME" => FunctionCode::SAVEGAME,
        "LOADGAME" => FunctionCode::LOADGAME,
        "SAVEDATA" => FunctionCode::SAVEDATA,
        "LOADDATA" => FunctionCode::LOADDATA,
        "DELDATA" => FunctionCode::DELDATA,
        "SAVEGLOBAL" => FunctionCode::SAVEGLOBAL,
        "LOADGLOBAL" => FunctionCode::LOADGLOBAL,
        "RESETDATA" => FunctionCode::RESETDATA,
        "RESETGLOBAL" => FunctionCode::RESETGLOBAL,
        "SIF" => FunctionCode::SIF,
        "IF" => FunctionCode::IF,
        "ELSE" => FunctionCode::ELSE,
        "ELSEIF" => FunctionCode::ELSEIF,
        "ENDIF" => FunctionCode::ENDIF,
        "SELECTCASE" => FunctionCode::SELECTCASE,
        "CASE" => FunctionCode::CASE,
        "CASEELSE" => FunctionCode::CASEELSE,
        "ENDSELECT" => FunctionCode::ENDSELECT,
        "REPEAT" => FunctionCode::REPEAT,
        "REND" => FunctionCode::REND,
        "FOR" => FunctionCode::FOR,
        "NEXT" => FunctionCode::NEXT,
        "WHILE" => FunctionCode::WHILE,
        "WEND" => FunctionCode::WEND,
        "DO" => FunctionCode::DO,
        "LOOP" => FunctionCode::LOOP,
        "CONTINUE" => FunctionCode::CONTINUE,
        "BREAK" => FunctionCode::BREAK,
        "RETURN" => FunctionCode::RETURN,
        "RETURNFORM" => FunctionCode::RETURNFORM,
        "RETURNF" => FunctionCode::RETURNF,
        "STRLEN" => FunctionCode::STRLEN,
        "STRLENFORM" => FunctionCode::STRLENFORM,
        "STRLENU" => FunctionCode::STRLENU,
        "STRLENFORMU" => FunctionCode::STRLENFORMU,
        "SWAPCHARA" => FunctionCode::SWAPCHARA,
        "COPYCHARA" => FunctionCode::COPYCHARA,
        "ADDCOPYCHARA" => FunctionCode::ADDCOPYCHARA,
        "SPLIT" => FunctionCode::SPLIT,
        "SETCOLOR" => FunctionCode::SETCOLOR,
        "SETCOLORBYNAME" => FunctionCode::SETCOLORBYNAME,
        "RESETCOLOR" => FunctionCode::RESETCOLOR,
        "SETBGCOLOR" => FunctionCode::SETBGCOLOR,
        "SETBGCOLORBYNAME" => FunctionCode::SETBGCOLORBYNAME,
        "RESETBGCOLOR" => FunctionCode::RESETBGCOLOR,
        "FONTBOLD" => FunctionCode::FONTBOLD,
        "FONTITALIC" => FunctionCode::FONTITALIC,
        "FONTREGULAR" => FunctionCode::FONTREGULAR,
        "SORTCHARA" => FunctionCode::SORTCHARA,
        "FONTSTYLE" => FunctionCode::FONTSTYLE,
        "ALIGNMENT" => FunctionCode::ALIGNMENT,
        "CUSTOMDRAWLINE" => FunctionCode::CUSTOMDRAWLINE,
        "DRAWLINEFORM" => FunctionCode::DRAWLINEFORM,
        "CLEARTEXTBOX" => FunctionCode::CLEARTEXTBOX,
        "SETFONT" => FunctionCode::SETFONT,
        "SWAP" => FunctionCode::SWAP,
        "RANDOMIZE" => FunctionCode::RANDOMIZE,
        "DUMPRAND" => FunctionCode::DUMPRAND,
        "INITRAND" => FunctionCode::INITRAND,
        "REDRAW" => FunctionCode::REDRAW,
        "CALLTRAIN" => FunctionCode::CALLTRAIN,
        "STOPCALLTRAIN" => FunctionCode::STOPCALLTRAIN,
        "DOTRAIN" => FunctionCode::DOTRAIN,
        "DATA" => FunctionCode::DATA,
        "DATAFORM" => FunctionCode::DATAFORM,
        "ENDDATA" => FunctionCode::ENDDATA,
        "DATALIST" => FunctionCode::DATALIST,
        "ENDLIST" => FunctionCode::ENDLIST,
        "STRDATA" => FunctionCode::STRDATA,
        "SETBIT" => FunctionCode::SETBIT,
        "CLEARBIT" => FunctionCode::CLEARBIT,
        "INVERTBIT" => FunctionCode::INVERTBIT,
        "DELALLCHARA" => FunctionCode::DELALLCHARA,
        "PICKUPCHARA" => FunctionCode::PICKUPCHARA,
        "VARSET" => FunctionCode::VARSET,
        "CVARSET" => FunctionCode::CVARSET,
        "RESET_STAIN" => FunctionCode::RESET_STAIN,
        "FORCEKANA" => FunctionCode::FORCEKANA,
        "SKIPDISP" => FunctionCode::SKIPDISP,
        "NOSKIP" => FunctionCode::NOSKIP,
        "ENDNOSKIP" => FunctionCode::ENDNOSKIP,
        "ARRAYSHIFT" => FunctionCode::ARRAYSHIFT,
        "ARRAYREMOVE" => FunctionCode::ARRAYREMOVE,
        "ARRAYSORT" => FunctionCode::ARRAYSORT,
        "ARRAYCOPY" => FunctionCode::ARRAYCOPY,
        "ARRAYSORTLOCALE" => FunctionCode::ARRAYSORTLOCALE,
        "MATCHALL" => FunctionCode::MATCHALL,
        "JUMP" => FunctionCode::JUMP,
        "CALL" => FunctionCode::CALL,
        "TRYJUMP" => FunctionCode::TRYJUMP,
        "TRYCALL" => FunctionCode::TRYCALL,
        "JUMPFORM" => FunctionCode::JUMPFORM,
        "CALLFORM" => FunctionCode::CALLFORM,
        "TRYJUMPFORM" => FunctionCode::TRYJUMPFORM,
        "TRYCALLFORM" => FunctionCode::TRYCALLFORM,
        "TRYCJUMP" => FunctionCode::TRYCJUMP,
        "TRYCCALL" => FunctionCode::TRYCCALL,
        "TRYCJUMPFORM" => FunctionCode::TRYCJUMPFORM,
        "TRYCCALLFORM" => FunctionCode::TRYCCALLFORM,
        "CALLEVENT" => FunctionCode::CALLEVENT,
        "CALLF" => FunctionCode::CALLF,
        "CALLFORMF" => FunctionCode::CALLFORMF,
        "RESTART" => FunctionCode::RESTART,
        "QUIT_AND_RESTART" => FunctionCode::QUIT_AND_RESTART,
        "FORCE_QUIT" => FunctionCode::FORCE_QUIT,
        "FORCE_QUIT_AND_RESTART" => FunctionCode::FORCE_QUIT_AND_RESTART,
        "FORCE_BEGIN" => FunctionCode::FORCE_BEGIN,
        "TRYCALLF" => FunctionCode::TRYCALLF,
        "TRYCALLFORMF" => FunctionCode::TRYCALLFORMF,
        "VARI" => FunctionCode::VARI,
        "VARS" => FunctionCode::VARS,
        "UPDATECHECK" => FunctionCode::UPDATECHECK,
        "CALLSHARP" => FunctionCode::CALLSHARP,
        "PLAYSOUND" => FunctionCode::PLAYSOUND,
        "STOPSOUND" => FunctionCode::STOPSOUND,
        "PLAYBGM" => FunctionCode::PLAYBGM,
        "STOPBGM" => FunctionCode::STOPBGM,
        "SETSOUNDVOLUME" => FunctionCode::SETSOUNDVOLUME,
        "SETBGMVOLUME" => FunctionCode::SETBGMVOLUME,
        "BITMAP_CACHE_ENABLE" => FunctionCode::BITMAP_CACHE_ENABLE,
        "GOTO" => FunctionCode::GOTO,
        "TRYGOTO" => FunctionCode::TRYGOTO,
        "GOTOFORM" => FunctionCode::GOTOFORM,
        "TRYGOTOFORM" => FunctionCode::TRYGOTOFORM,
        "TRYCGOTO" => FunctionCode::TRYCGOTO,
        "TRYCGOTOFORM" => FunctionCode::TRYCGOTOFORM,
        "CATCH" => FunctionCode::CATCH,
        "ENDCATCH" => FunctionCode::ENDCATCH,
        "TRYCALLLIST" => FunctionCode::TRYCALLLIST,
        "TRYJUMPLIST" => FunctionCode::TRYJUMPLIST,
        "TRYGOTOLIST" => FunctionCode::TRYGOTOLIST,
        "FUNC" => FunctionCode::FUNC,
        "ENDFUNC" => FunctionCode::ENDFUNC,
        "DEBUGPRINT" => FunctionCode::DEBUGPRINT,
        "DEBUGPRINTL" => FunctionCode::DEBUGPRINTL,
        "DEBUGPRINTFORM" => FunctionCode::DEBUGPRINTFORM,
        "DEBUGPRINTFORML" => FunctionCode::DEBUGPRINTFORML,
        "DEBUGCLEAR" => FunctionCode::DEBUGCLEAR,
        "ASSERT" => FunctionCode::ASSERT,
        "THROW" => FunctionCode::THROW,
        "SAVEVAR" => FunctionCode::SAVEVAR,
        "LOADVAR" => FunctionCode::LOADVAR,
        "SAVECHARA" => FunctionCode::SAVECHARA,
        "LOADCHARA" => FunctionCode::LOADCHARA,
        "REF" => FunctionCode::REF,
        "REFBYNAME" => FunctionCode::REFBYNAME,
        "HTML_PRINT" => FunctionCode::HTML_PRINT,
        "HTML_TAGSPLIT" => FunctionCode::HTML_TAGSPLIT,
        "PRINT_IMG" => FunctionCode::PRINT_IMG,
        "PRINT_RECT" => FunctionCode::PRINT_RECT,
        "PRINT_SPACE" => FunctionCode::PRINT_SPACE,
        "TOOLTIP_SETCOLOR" => FunctionCode::TOOLTIP_SETCOLOR,
        "TOOLTIP_SETDELAY" => FunctionCode::TOOLTIP_SETDELAY,
        "TOOLTIP_SETDURATION" => FunctionCode::TOOLTIP_SETDURATION,
        "INPUTMOUSEKEY" => FunctionCode::INPUTMOUSEKEY,
        "VARSIZE" => FunctionCode::VARSIZE,
        "GETTIME" => FunctionCode::GETTIME,
        "POWER" => FunctionCode::POWER,
        "PRINTCPERLINE" => FunctionCode::PRINTCPERLINE,
        "SAVENOS" => FunctionCode::SAVENOS,
        "ENCODETOUNI" => FunctionCode::ENCODETOUNI,
        "LLM_CHAT" => FunctionCode::LLM_CHAT,
        "LLM_STREAM" => FunctionCode::LLM_STREAM,
        "LLM_JSON" => FunctionCode::LLM_JSON,
        "LLM_CANCEL" => FunctionCode::LLM_CANCEL,
        "DT_COLUMN_OPTIONS" => FunctionCode::DT_COLUMN_OPTIONS,
        "LLM_MEM_ADD" => FunctionCode::LLM_MEM_ADD,
        "LLM_MEM_SEARCH" => FunctionCode::LLM_MEM_SEARCH,
        "LLM_HISTORY_ADD" => FunctionCode::LLM_HISTORY_ADD,
        "LLM_HISTORY_CLEAR" => FunctionCode::LLM_HISTORY_CLEAR,
        "LLM_HISTORY_POP" => FunctionCode::LLM_HISTORY_POP,
        "LLM_IMAGE" => FunctionCode::LLM_IMAGE,
        _ => return None,
    })
}

pub fn match_close_name(open: FunctionCode) -> &'static str {
    match open {
        FunctionCode::IF => "ENDIF",
        FunctionCode::SELECTCASE => "ENDSELECT",
        FunctionCode::REPEAT => "REND",
        FunctionCode::FOR => "NEXT",
        FunctionCode::WHILE => "WEND",
        FunctionCode::DO => "LOOP",
        FunctionCode::NOSKIP => "ENDNOSKIP",
        FunctionCode::DATALIST => "ENDLIST",
        FunctionCode::STRDATA => "ENDDATA",
        c if c.is_print_data() => "ENDDATA",
        c if c.is_try_c() => "ENDCATCH",
        c if c.is_try_list() => "ENDFUNC",
        _ => "END",
    }
}

pub fn instruction_meta(code: FunctionCode) -> InstructionMeta {
    use ArgKind as A;
    use FunctionCode as C;
    use InstructionFlags as F;

    const MS: F = F::METHOD_SAFE;
    const FC: F = F::FLOW_CONTROL;
    const PT: F = F::PARTIAL;
    const SF: F = F::SIF_FORBIDDEN;
    const DB: F = F::DEBUG_FUNC;
    const FSA: F = F::FORCE_SETARG;
    const EX: F = F::EXTENDED;

    let m = |name: &'static str, flags: F, arg_kind: A| InstructionMeta {
        code,
        canonical_name: name,
        flags,
        arg_kind,
    };

    match code {
        C::Null => m("", F::NONE, A::Void),
        C::Set => m("SET", MS.or(EX), A::SpSet),
        C::Method => m("METHOD", MS.or(EX), A::SpMethod),

        C::PRINT => m("PRINT", MS, A::StrRaw),
        C::PRINTL => m("PRINTL", MS, A::StrRaw),
        C::PRINTW => m("PRINTW", F::NONE, A::StrRaw),
        C::PRINTV => m("PRINTV", MS, A::SpPrintV),
        C::PRINTVL => m("PRINTVL", MS, A::SpPrintV),
        C::PRINTVW => m("PRINTVW", F::NONE, A::SpPrintV),
        C::PRINTS => m("PRINTS", MS, A::StrExpression),
        C::PRINTSL => m("PRINTSL", MS, A::StrExpression),
        C::PRINTSW => m("PRINTSW", F::NONE, A::StrExpression),
        C::PRINTFORM => m("PRINTFORM", MS, A::FormStr),
        C::PRINTFORML => m("PRINTFORML", MS, A::FormStr),
        C::PRINTFORMW => m("PRINTFORMW", F::NONE, A::FormStr),
        C::PRINTN => m("PRINTN", EX, A::StrRaw),
        C::PRINTVN => m("PRINTVN", EX, A::SpPrintV),
        C::PRINTSN => m("PRINTSN", EX, A::StrExpression),
        C::PRINTFORMN => m("PRINTFORMN", EX, A::FormStr),
        C::PRINTFORMSN => m("PRINTFORMSN", EX, A::StrExpression),
        C::INPUTANY => m("INPUTANY", EX, A::Void),
        C::BINPUT => m("BINPUT", EX, A::SpInput),
        C::BINPUTS => m("BINPUTS", EX, A::SpInputS),
        C::ONEBINPUT => m("ONEBINPUT", EX, A::SpInput),
        C::ONEBINPUTS => m("ONEBINPUTS", EX, A::SpInputS),
        C::SKIPLOG => m("SKIPLOG", MS.or(EX), A::IntExpression),
        C::HTML_PRINT_ISLAND => m("HTML_PRINT_ISLAND", MS.or(EX), A::SpHtmlPrint),
        C::HTML_PRINT_ISLAND_CLEAR => m("HTML_PRINT_ISLAND_CLEAR", MS.or(EX), A::Void),
        C::TOOLTIP_SETFONT => m("TOOLTIP_SETFONT", MS.or(EX), A::StrExpression),
        C::TOOLTIP_SETFONTSIZE => m("TOOLTIP_SETFONTSIZE", MS.or(EX), A::IntExpression),
        C::TOOLTIP_CUSTOM => m("TOOLTIP_CUSTOM", MS.or(EX), A::IntExpression),
        C::TOOLTIP_FORMAT => m("TOOLTIP_FORMAT", MS.or(EX), A::IntExpression),
        C::TOOLTIP_IMG => m("TOOLTIP_IMG", MS.or(EX), A::IntExpression),
        C::SETBGIMAGE => m("SETBGIMAGE", MS.or(EX), A::SpSetBgImage),
        C::REMOVEBGIMAGE => m("REMOVEBGIMAGE", MS.or(EX), A::SpRemoveBgImage),
        C::CLEARBGIMAGE => m("CLEARBGIMAGE", MS.or(EX), A::Void),
        C::PRINTFORMS => m("PRINTFORMS", MS, A::StrExpression),
        C::PRINTFORMSL => m("PRINTFORMSL", MS, A::StrExpression),
        C::PRINTFORMSW => m("PRINTFORMSW", F::NONE, A::StrExpression),

        C::PRINTK => m("PRINTK", MS.or(EX), A::StrRaw),
        C::PRINTKL => m("PRINTKL", MS.or(EX), A::StrRaw),
        C::PRINTKW => m("PRINTKW", EX, A::StrRaw),
        C::PRINTVK => m("PRINTVK", MS.or(EX), A::SpPrintV),
        C::PRINTVKL => m("PRINTVKL", MS.or(EX), A::SpPrintV),
        C::PRINTVKW => m("PRINTVKW", EX, A::SpPrintV),
        C::PRINTSK => m("PRINTSK", MS.or(EX), A::StrExpression),
        C::PRINTSKL => m("PRINTSKL", MS.or(EX), A::StrExpression),
        C::PRINTSKW => m("PRINTSKW", EX, A::StrExpression),
        C::PRINTFORMK => m("PRINTFORMK", MS.or(EX), A::FormStr),
        C::PRINTFORMKL => m("PRINTFORMKL", MS.or(EX), A::FormStr),
        C::PRINTFORMKW => m("PRINTFORMKW", EX, A::FormStr),
        C::PRINTFORMSK => m("PRINTFORMSK", MS.or(EX), A::StrExpression),
        C::PRINTFORMSKL => m("PRINTFORMSKL", MS.or(EX), A::StrExpression),
        C::PRINTFORMSKW => m("PRINTFORMSKW", EX, A::StrExpression),

        C::PRINTD => m("PRINTD", MS.or(EX), A::StrRaw),
        C::PRINTDL => m("PRINTDL", MS.or(EX), A::StrRaw),
        C::PRINTDW => m("PRINTDW", EX, A::StrRaw),
        C::PRINTVD => m("PRINTVD", MS.or(EX), A::SpPrintV),
        C::PRINTVDL => m("PRINTVDL", MS.or(EX), A::SpPrintV),
        C::PRINTVDW => m("PRINTVDW", EX, A::SpPrintV),
        C::PRINTSD => m("PRINTSD", MS.or(EX), A::StrExpression),
        C::PRINTSDL => m("PRINTSDL", MS.or(EX), A::StrExpression),
        C::PRINTSDW => m("PRINTSDW", EX, A::StrExpression),
        C::PRINTFORMD => m("PRINTFORMD", MS.or(EX), A::FormStr),
        C::PRINTFORMDL => m("PRINTFORMDL", MS.or(EX), A::FormStr),
        C::PRINTFORMDW => m("PRINTFORMDW", EX, A::FormStr),
        C::PRINTFORMSD => m("PRINTFORMSD", MS.or(EX), A::StrExpression),
        C::PRINTFORMSDL => m("PRINTFORMSDL", MS.or(EX), A::StrExpression),
        C::PRINTFORMSDW => m("PRINTFORMSDW", EX, A::StrExpression),

        C::PRINTSINGLE => m("PRINTSINGLE", MS.or(EX), A::StrRaw),
        C::PRINTSINGLEV => m("PRINTSINGLEV", MS.or(EX), A::SpPrintV),
        C::PRINTSINGLES => m("PRINTSINGLES", MS.or(EX), A::StrExpression),
        C::PRINTSINGLEFORM => m("PRINTSINGLEFORM", MS.or(EX), A::FormStr),
        C::PRINTSINGLEFORMS => m("PRINTSINGLEFORMS", MS.or(EX), A::StrExpression),
        C::PRINTSINGLEK => m("PRINTSINGLEK", MS.or(EX), A::StrRaw),
        C::PRINTSINGLEVK => m("PRINTSINGLEVK", MS.or(EX), A::SpPrintV),
        C::PRINTSINGLESK => m("PRINTSINGLESK", MS.or(EX), A::StrExpression),
        C::PRINTSINGLEFORMK => m("PRINTSINGLEFORMK", MS.or(EX), A::FormStr),
        C::PRINTSINGLEFORMSK => m("PRINTSINGLEFORMSK", MS.or(EX), A::StrExpression),
        C::PRINTSINGLED => m("PRINTSINGLED", MS.or(EX), A::StrRaw),
        C::PRINTSINGLEVD => m("PRINTSINGLEVD", MS.or(EX), A::SpPrintV),
        C::PRINTSINGLESD => m("PRINTSINGLESD", MS.or(EX), A::StrExpression),
        C::PRINTSINGLEFORMD => m("PRINTSINGLEFORMD", MS.or(EX), A::FormStr),
        C::PRINTSINGLEFORMSD => m("PRINTSINGLEFORMSD", MS.or(EX), A::StrExpression),

        C::PRINTC => m("PRINTC", MS, A::StrRaw),
        C::PRINTLC => m("PRINTLC", MS, A::StrRaw),
        C::PRINTFORMC => m("PRINTFORMC", MS, A::FormStr),
        C::PRINTFORMLC => m("PRINTFORMLC", MS, A::FormStr),
        C::PRINTCK => m("PRINTCK", MS.or(EX), A::StrRaw),
        C::PRINTLCK => m("PRINTLCK", MS.or(EX), A::StrRaw),
        C::PRINTFORMCK => m("PRINTFORMCK", MS.or(EX), A::FormStr),
        C::PRINTFORMLCK => m("PRINTFORMLCK", MS.or(EX), A::FormStr),
        C::PRINTCD => m("PRINTCD", MS.or(EX), A::StrRaw),
        C::PRINTLCD => m("PRINTLCD", MS.or(EX), A::StrRaw),
        C::PRINTFORMCD => m("PRINTFORMCD", MS.or(EX), A::FormStr),
        C::PRINTFORMLCD => m("PRINTFORMLCD", MS.or(EX), A::FormStr),

        C::PRINTDATA => m("PRINTDATA", MS.or(FC).or(SF).or(EX).or(FSA), A::SpPrintData),
        C::PRINTDATAL => m("PRINTDATAL", MS.or(FC).or(SF).or(EX).or(FSA), A::SpPrintData),
        C::PRINTDATAW => m("PRINTDATAW", FC.or(SF).or(EX).or(FSA), A::SpPrintData),
        C::PRINTDATAK => m("PRINTDATAK", MS.or(FC).or(SF).or(EX).or(FSA), A::SpPrintData),
        C::PRINTDATAKL => m("PRINTDATAKL", MS.or(FC).or(SF).or(EX).or(FSA), A::SpPrintData),
        C::PRINTDATAKW => m("PRINTDATAKW", FC.or(SF).or(EX).or(FSA), A::SpPrintData),
        C::PRINTDATAD => m("PRINTDATAD", MS.or(FC).or(SF).or(EX).or(FSA), A::SpPrintData),
        C::PRINTDATADL => m("PRINTDATADL", MS.or(FC).or(SF).or(EX).or(FSA), A::SpPrintData),
        C::PRINTDATADW => m("PRINTDATADW", FC.or(SF).or(EX).or(FSA), A::SpPrintData),

        C::PRINTBUTTON => m("PRINTBUTTON", MS.or(EX), A::SpPrintButton),
        C::PRINTBUTTONC => m("PRINTBUTTONC", MS.or(EX), A::SpPrintButton),
        C::PRINTBUTTONLC => m("PRINTBUTTONLC", MS.or(EX), A::SpPrintButton),
        C::PRINTPLAIN => m("PRINTPLAIN", MS.or(EX), A::StrRaw),
        C::PRINTPLAINFORM => m("PRINTPLAINFORM", MS.or(EX), A::FormStr),
        C::PRINT_ABL => m("PRINT_ABL", MS, A::IntExpression),
        C::PRINT_TALENT => m("PRINT_TALENT", MS, A::IntExpression),
        C::PRINT_MARK => m("PRINT_MARK", MS, A::IntExpression),
        C::PRINT_EXP => m("PRINT_EXP", MS, A::IntExpression),
        C::PRINT_PALAM => m("PRINT_PALAM", MS, A::IntExpression),
        C::PRINT_ITEM => m("PRINT_ITEM", MS, A::Void),
        C::PRINT_SHOPITEM => m("PRINT_SHOPITEM", MS, A::Void),
        C::DRAWLINE => m("DRAWLINE", MS, A::Void),
        C::BAR => m("BAR", MS, A::SpBar),
        C::BARL => m("BARL", MS, A::SpBar),
        C::TIMES => m("TIMES", MS, A::SpTimes),
        C::WAIT => m("WAIT", F::NONE, A::Void),
        C::INPUT => m("INPUT", F::NONE, A::SpInput),
        C::INPUTS => m("INPUTS", EX, A::SpInputS),
        C::TINPUT => m("TINPUT", EX, A::SpTInput),
        C::TINPUTS => m("TINPUTS", EX, A::SpTInputS),
        C::TONEINPUT => m("TONEINPUT", EX, A::SpTInput),
        C::TONEINPUTS => m("TONEINPUTS", EX, A::SpTInputS),
        C::TWAIT => m("TWAIT", EX, A::SpTWait),
        C::WAITANYKEY => m("WAITANYKEY", EX, A::Void),
        C::FORCEWAIT => m("FORCEWAIT", EX, A::Void),
        C::ONEINPUT => m("ONEINPUT", EX, A::SpInput),
        C::ONEINPUTS => m("ONEINPUTS", EX, A::SpInputS),
        C::CLEARLINE => m("CLEARLINE", MS.or(EX), A::IntExpression),
        C::REUSELASTLINE => m("REUSELASTLINE", MS.or(EX), A::FormStrNullable),
        C::AWAIT => m("AWAIT", EX, A::IntExpressionNullable),
        C::UPCHECK => m("UPCHECK", MS, A::Void),
        C::CUPCHECK => m("CUPCHECK", MS.or(EX), A::IntExpression),
        C::ADDCHARA => m("ADDCHARA", MS, A::IntAny),
        C::ADDSPCHARA => m("ADDSPCHARA", MS, A::IntAny),
        C::ADDDEFCHARA => m("ADDDEFCHARA", MS, A::Void),
        C::ADDVOIDCHARA => m("ADDVOIDCHARA", MS.or(EX), A::Void),
        C::DELCHARA => m("DELCHARA", MS, A::IntAny),
        C::PUTFORM => m("PUTFORM", MS, A::FormStrNullable),
        C::QUIT => m("QUIT", F::NONE, A::Void),
        C::OUTPUTLOG => m("OUTPUTLOG", MS, A::SpOutputLog),
        C::BEGIN => m("BEGIN", F::NONE, A::StrRaw),
        C::SAVEGAME => m("SAVEGAME", F::NONE, A::Void),
        C::LOADGAME => m("LOADGAME", F::NONE, A::Void),
        C::SAVEDATA => m("SAVEDATA", MS.or(EX), A::SpSaveData),
        C::LOADDATA => m("LOADDATA", EX, A::IntExpression),
        C::DELDATA => m("DELDATA", MS.or(EX), A::IntExpression),
        C::SAVEGLOBAL => m("SAVEGLOBAL", MS.or(EX), A::Void),
        C::LOADGLOBAL => m("LOADGLOBAL", MS.or(EX), A::Void),
        C::RESETDATA => m("RESETDATA", MS.or(EX), A::Void),
        C::RESETGLOBAL => m("RESETGLOBAL", MS.or(EX), A::Void),

        // Flow control & blocks
        C::SIF => m("SIF", MS.or(FC).or(SF).or(FSA), A::IntExpression),
        C::IF => m("IF", MS.or(FC).or(SF).or(FSA), A::IntExpression),
        C::ELSE => m("ELSE", MS.or(FC).or(PT).or(SF).or(FSA), A::Void),
        C::ELSEIF => m("ELSEIF", MS.or(FC).or(PT).or(SF).or(FSA), A::IntExpression),
        C::ENDIF => m("ENDIF", MS.or(FC).or(PT).or(SF).or(FSA), A::Void),
        C::SELECTCASE => m("SELECTCASE", MS.or(FC).or(SF).or(EX).or(FSA), A::SelectCase),
        C::CASE => m("CASE", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Case),
        C::CASEELSE => m("CASEELSE", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),
        C::ENDSELECT => m("ENDSELECT", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),
        C::REPEAT => m("REPEAT", MS.or(FC).or(SF).or(FSA), A::IntExpression),
        C::REND => m("REND", MS.or(FC).or(PT).or(SF).or(FSA), A::Void),
        C::FOR => m("FOR", MS.or(FC).or(SF).or(EX).or(FSA), A::SpForNext),
        C::NEXT => m("NEXT", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),
        C::WHILE => m("WHILE", MS.or(FC).or(SF).or(EX).or(FSA), A::IntExpression),
        C::WEND => m("WEND", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),
        C::DO => m("DO", MS.or(FC).or(SF).or(EX).or(FSA), A::Void),
        C::LOOP => m("LOOP", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::IntExpression),
        C::CONTINUE => m("CONTINUE", MS.or(FC).or(FSA), A::Void),
        C::BREAK => m("BREAK", MS.or(FC).or(FSA), A::Void),
        C::RETURN => m("RETURN", FC.or(FSA), A::SpReturn),
        C::RETURNFORM => m("RETURNFORM", FC.or(EX).or(FSA), A::SpReturnForm),
        C::RETURNF => m("RETURNF", MS.or(FC).or(EX).or(FSA), A::SpReturnF),

        C::STRLEN => m("STRLEN", MS.or(EX), A::StrExpression),
        C::STRLENFORM => m("STRLENFORM", MS.or(EX), A::FormStrNullable),
        C::STRLENU => m("STRLENU", MS.or(EX), A::StrExpression),
        C::STRLENFORMU => m("STRLENFORMU", MS.or(EX), A::FormStrNullable),
        C::SWAPCHARA => m("SWAPCHARA", MS.or(EX), A::IntAny),
        C::COPYCHARA => m("COPYCHARA", MS.or(EX), A::IntAny),
        C::ADDCOPYCHARA => m("ADDCOPYCHARA", MS.or(EX), A::IntAny),
        C::SPLIT => m("SPLIT", MS.or(EX), A::SpSplit),
        C::SETCOLOR => m("SETCOLOR", MS.or(EX), A::SpColor),
        C::SETCOLORBYNAME => m("SETCOLORBYNAME", MS.or(EX), A::SpColorByName),
        C::RESETCOLOR => m("RESETCOLOR", MS.or(EX), A::Void),
        C::SETBGCOLOR => m("SETBGCOLOR", MS.or(EX), A::SpColor),
        C::SETBGCOLORBYNAME => m("SETBGCOLORBYNAME", MS.or(EX), A::SpColorByName),
        C::RESETBGCOLOR => m("RESETBGCOLOR", MS.or(EX), A::Void),
        C::FONTBOLD => m("FONTBOLD", MS.or(EX), A::Void),
        C::FONTITALIC => m("FONTITALIC", MS.or(EX), A::Void),
        C::FONTREGULAR => m("FONTREGULAR", MS.or(EX), A::Void),
        C::SORTCHARA => m("SORTCHARA", MS.or(EX), A::SpSortChara),
        C::FONTSTYLE => m("FONTSTYLE", MS.or(EX), A::IntExpressionNullable),
        C::ALIGNMENT => m("ALIGNMENT", MS.or(EX), A::SpAlignment),
        C::CUSTOMDRAWLINE => m("CUSTOMDRAWLINE", MS.or(EX), A::StrRaw),
        C::DRAWLINEFORM => m("DRAWLINEFORM", MS.or(EX), A::FormStrNullable),
        C::CLEARTEXTBOX => m("CLEARTEXTBOX", MS.or(EX), A::Void),
        C::SETFONT => m("SETFONT", MS.or(EX), A::StrExpressionNullable),
        C::SWAP => m("SWAP", MS.or(EX), A::SpSwap),
        C::RANDOMIZE => m("RANDOMIZE", MS.or(EX), A::IntExpressionNullable),
        C::DUMPRAND => m("DUMPRAND", MS.or(EX), A::Void),
        C::INITRAND => m("INITRAND", MS.or(EX), A::Void),
        C::REDRAW => m("REDRAW", MS.or(EX), A::IntExpression),
        C::CALLTRAIN => m("CALLTRAIN", EX, A::IntExpression),
        C::STOPCALLTRAIN => m("STOPCALLTRAIN", EX, A::Void),
        C::DOTRAIN => m("DOTRAIN", EX, A::IntExpression),

        C::DATA => m("DATA", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::StrRaw),
        C::DATAFORM => m("DATAFORM", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::FormStrNullable),
        C::ENDDATA => m("ENDDATA", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),
        C::DATALIST => m("DATALIST", MS.or(FC).or(SF).or(EX).or(FSA), A::Void),
        C::ENDLIST => m("ENDLIST", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),
        C::STRDATA => m("STRDATA", MS.or(FC).or(SF).or(EX).or(FSA), A::SpStrData),

        C::SETBIT => m("SETBIT", MS.or(EX), A::SpBit),
        C::CLEARBIT => m("CLEARBIT", MS.or(EX), A::SpBit),
        C::INVERTBIT => m("INVERTBIT", MS.or(EX), A::SpBit),
        C::DELALLCHARA => m("DELALLCHARA", MS.or(EX), A::Void),
        C::PICKUPCHARA => m("PICKUPCHARA", MS.or(EX), A::IntAny),
        C::VARSET => m("VARSET", MS.or(EX), A::SpVarSet),
        C::CVARSET => m("CVARSET", MS.or(EX), A::SpCVarSet),
        C::RESET_STAIN => m("RESET_STAIN", MS.or(EX), A::IntExpression),
        C::FORCEKANA => m("FORCEKANA", EX, A::IntExpression),
        C::SKIPDISP => m("SKIPDISP", EX, A::IntExpression),
        C::NOSKIP => m("NOSKIP", MS.or(FC).or(SF).or(EX).or(FSA), A::Void),
        C::ENDNOSKIP => m("ENDNOSKIP", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),
        C::ARRAYSHIFT => m("ARRAYSHIFT", MS.or(EX), A::SpArrayShift),
        C::ARRAYREMOVE => m("ARRAYREMOVE", MS.or(EX), A::SpArrayRemove),
        C::ARRAYSORT => m("ARRAYSORT", MS.or(EX), A::SpArraySort),
        C::ARRAYSORTLOCALE => m("ARRAYSORTLOCALE", MS.or(EX), A::SpArraySortLocale),
        C::MATCHALL => m("MATCHALL", MS.or(EX), A::SpMatchAll),
        C::ARRAYCOPY => m("ARRAYCOPY", MS.or(EX), A::SpArrayCopy),

        C::JUMP => m("JUMP", FC.or(FSA), A::SpJump),
        C::CALL => m("CALL", FC.or(FSA), A::SpCall),
        C::TRYJUMP => m("TRYJUMP", FC.or(EX).or(FSA), A::SpJump),
        C::TRYCALL => m("TRYCALL", FC.or(EX).or(FSA), A::SpCall),
        C::JUMPFORM => m("JUMPFORM", FC.or(EX).or(FSA), A::SpJumpForm),
        C::CALLFORM => m("CALLFORM", FC.or(EX).or(FSA), A::SpCallForm),
        C::TRYJUMPFORM => m("TRYJUMPFORM", FC.or(EX).or(FSA), A::SpJumpForm),
        C::TRYCALLFORM => m("TRYCALLFORM", FC.or(EX).or(FSA), A::SpCallForm),
        C::TRYCJUMP => m("TRYCJUMP", FC.or(SF).or(EX).or(FSA), A::SpJump),
        C::TRYCCALL => m("TRYCCALL", FC.or(SF).or(EX).or(FSA), A::SpCall),
        C::TRYCJUMPFORM => m("TRYCJUMPFORM", FC.or(SF).or(EX).or(FSA), A::SpJumpForm),
        C::TRYCCALLFORM => m("TRYCCALLFORM", FC.or(SF).or(EX).or(FSA), A::SpCallForm),
        C::CALLEVENT => m("CALLEVENT", FC.or(EX).or(FSA), A::SpCallEvent),
        C::CALLF => m("CALLF", MS.or(FC).or(EX).or(FSA), A::SpCallF),
        C::CALLFORMF => m("CALLFORMF", MS.or(FC).or(EX).or(FSA), A::SpCallFormF),
        C::RESTART => m("RESTART", MS.or(FC).or(FSA), A::Void),
        C::QUIT_AND_RESTART => m("QUIT_AND_RESTART", EX, A::Void),
        C::FORCE_QUIT => m("FORCE_QUIT", EX, A::Void),
        C::FORCE_QUIT_AND_RESTART => m("FORCE_QUIT_AND_RESTART", EX, A::Void),
        C::FORCE_BEGIN => m("FORCE_BEGIN", EX, A::StrRaw),
        C::TRYCALLF => m("TRYCALLF", MS.or(FC).or(EX).or(FSA), A::SpCallF),
        C::TRYCALLFORMF => m("TRYCALLFORMF", MS.or(FC).or(EX).or(FSA), A::SpCallFormF),
        // VARI/VARS register a function-local DYNAMIC variable at load time (erb_loader); the
        // statement itself does nothing at run time.
        C::VARI => m("VARI", MS.or(EX), A::StrRaw),
        C::VARS => m("VARS", MS.or(EX), A::StrRaw),
        C::UPDATECHECK => m("UPDATECHECK", EX, A::Void),
        C::CALLSHARP => m("CALLSHARP", EX, A::StrRaw),
        C::PLAYSOUND => m("PLAYSOUND", MS.or(EX), A::SpOutputLog),
        C::STOPSOUND => m("STOPSOUND", MS.or(EX), A::Void),
        C::PLAYBGM => m("PLAYBGM", MS.or(EX), A::StrExpression),
        C::STOPBGM => m("STOPBGM", MS.or(EX), A::Void),
        C::SETSOUNDVOLUME => m("SETSOUNDVOLUME", MS.or(EX), A::IntExpression),
        C::SETBGMVOLUME => m("SETBGMVOLUME", MS.or(EX), A::IntExpression),
        // Text bitmap caching is a WinForms rendering detail; accepted and ignored.
        C::BITMAP_CACHE_ENABLE => m("BITMAP_CACHE_ENABLE", MS.or(EX), A::IntExpression),
        C::GOTO => m("GOTO", MS.or(FC).or(FSA), A::SpGoto),
        C::TRYGOTO => m("TRYGOTO", MS.or(FC).or(EX).or(FSA), A::SpGoto),
        C::GOTOFORM => m("GOTOFORM", MS.or(FC).or(EX).or(FSA), A::SpGotoForm),
        C::TRYGOTOFORM => m("TRYGOTOFORM", MS.or(FC).or(EX).or(FSA), A::SpGotoForm),
        C::TRYCGOTO => m("TRYCGOTO", MS.or(FC).or(SF).or(EX).or(FSA), A::SpGoto),
        C::TRYCGOTOFORM => m("TRYCGOTOFORM", MS.or(FC).or(SF).or(EX).or(FSA), A::SpGotoForm),
        C::CATCH => m("CATCH", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),
        C::ENDCATCH => m("ENDCATCH", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),
        C::TRYCALLLIST => m("TRYCALLLIST", FC.or(SF).or(EX).or(FSA), A::Void),
        C::TRYJUMPLIST => m("TRYJUMPLIST", FC.or(SF).or(EX).or(FSA), A::Void),
        C::TRYGOTOLIST => m("TRYGOTOLIST", MS.or(FC).or(SF).or(EX).or(FSA), A::Void),
        C::FUNC => m("FUNC", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::SpFunc),
        C::ENDFUNC => m("ENDFUNC", MS.or(FC).or(PT).or(SF).or(EX).or(FSA), A::Void),

        C::DEBUGPRINT => m("DEBUGPRINT", MS.or(EX).or(DB), A::StrRaw),
        C::DEBUGPRINTL => m("DEBUGPRINTL", MS.or(EX).or(DB), A::StrRaw),
        C::DEBUGPRINTFORM => m("DEBUGPRINTFORM", MS.or(EX).or(DB), A::FormStrNullable),
        C::DEBUGPRINTFORML => m("DEBUGPRINTFORML", MS.or(EX).or(DB), A::FormStrNullable),
        C::DEBUGCLEAR => m("DEBUGCLEAR", MS.or(EX).or(DB), A::Void),
        C::ASSERT => m("ASSERT", MS.or(EX).or(DB), A::IntExpression),
        C::THROW => m("THROW", MS.or(FC).or(EX), A::FormStrNullable),
        C::SAVEVAR => m("SAVEVAR", MS.or(EX), A::SpSaveVar),
        C::LOADVAR => m("LOADVAR", MS.or(EX), A::StrExpression),
        C::SAVECHARA => m("SAVECHARA", MS.or(EX), A::SpSaveChara),
        C::LOADCHARA => m("LOADCHARA", MS.or(EX), A::StrExpression),
        C::REF => m("REF", MS.or(EX), A::SpRef),
        C::REFBYNAME => m("REFBYNAME", MS.or(EX), A::SpRefByName),
        C::HTML_PRINT => m("HTML_PRINT", MS.or(EX), A::SpHtmlPrint),
        C::HTML_TAGSPLIT => m("HTML_TAGSPLIT", MS.or(EX), A::SpHtmlTagSplit),
        C::PRINT_IMG => m("PRINT_IMG", MS.or(EX), A::SpPrintImg),
        C::PRINT_RECT => m("PRINT_RECT", MS.or(EX), A::SpPrintRect),
        C::PRINT_SPACE => m("PRINT_SPACE", MS.or(EX), A::IntExpression),
        C::TOOLTIP_SETCOLOR => m("TOOLTIP_SETCOLOR", MS.or(EX), A::SpTooltipColor),
        C::TOOLTIP_SETDELAY => m("TOOLTIP_SETDELAY", MS.or(EX), A::IntExpression),
        C::TOOLTIP_SETDURATION => m("TOOLTIP_SETDURATION", MS.or(EX), A::IntExpression),
        C::INPUTMOUSEKEY => m("INPUTMOUSEKEY", EX, A::IntExpressionNullable),
        C::VARSIZE => m("VARSIZE", MS.or(EX), A::SpVarSize),
        C::GETTIME => m("GETTIME", MS.or(EX), A::Void),
        C::POWER => m("POWER", MS.or(EX), A::SpPower),
        C::PRINTCPERLINE => m("PRINTCPERLINE", MS.or(EX), A::SpGetInt),
        C::SAVENOS => m("SAVENOS", MS.or(EX), A::SpGetInt),
        C::ENCODETOUNI => m("ENCODETOUNI", MS.or(EX), A::FormStrNullable),
        C::LLM_CHAT => m("LLM_CHAT", EX, A::SpLlm),
        C::LLM_STREAM => m("LLM_STREAM", EX, A::SpLlm),
        C::LLM_JSON => m("LLM_JSON", EX, A::SpLlm),
        C::LLM_CANCEL => m("LLM_CANCEL", EX, A::Void),
        C::DT_COLUMN_OPTIONS => m("DT_COLUMN_OPTIONS", MS.or(EX), A::SpDtColumnOptions),
        C::LLM_MEM_ADD => m("LLM_MEM_ADD", EX, A::SpLlm),
        C::LLM_MEM_SEARCH => m("LLM_MEM_SEARCH", EX, A::SpLlm),
        C::LLM_HISTORY_ADD => m("LLM_HISTORY_ADD", EX, A::SpLlm),
        C::LLM_HISTORY_CLEAR => m("LLM_HISTORY_CLEAR", EX, A::SpLlm),
        C::LLM_HISTORY_POP => m("LLM_HISTORY_POP", EX, A::SpLlm),
        C::LLM_IMAGE => m("LLM_IMAGE", EX, A::SpLlm),
    }
}

pub use crate::argument::DtColumnOption;

#[cfg(test)]
mod print_props_tests {
    use super::*;

    #[test]
    fn print_props_match_legacy_dispatch() {
        use FunctionCode::*;
        let legacy_print_codes = [
            PRINT, PRINTL, PRINTW, PRINTV, PRINTVL, PRINTVW, PRINTS, PRINTSL, PRINTSW, PRINTFORM,
            PRINTFORML, PRINTFORMW, PRINTFORMS, PRINTFORMSL, PRINTFORMSW, PRINTK, PRINTKL, PRINTKW,
            PRINTVK, PRINTVKL, PRINTVKW, PRINTSK, PRINTSKL, PRINTSKW, PRINTFORMK, PRINTFORMKL,
            PRINTFORMKW, PRINTFORMSK, PRINTFORMSKL, PRINTFORMSKW, PRINTD, PRINTDL, PRINTDW, PRINTVD,
            PRINTVDL, PRINTVDW, PRINTSD, PRINTSDL, PRINTSDW, PRINTFORMD, PRINTFORMDL, PRINTFORMDW,
            PRINTFORMSD, PRINTFORMSDL, PRINTFORMSDW, PRINTSINGLE, PRINTSINGLEV, PRINTSINGLES,
            PRINTSINGLEFORM, PRINTSINGLEFORMS, PRINTSINGLEK, PRINTSINGLEVK, PRINTSINGLESK,
            PRINTSINGLEFORMK, PRINTSINGLEFORMSK, PRINTSINGLED, PRINTSINGLEVD, PRINTSINGLESD,
            PRINTSINGLEFORMD, PRINTSINGLEFORMSD, PRINTC, PRINTLC, PRINTFORMC, PRINTFORMLC, PRINTCK,
            PRINTLCK, PRINTFORMCK, PRINTFORMLCK, PRINTCD, PRINTLCD, PRINTFORMCD, PRINTFORMLCD,
            PRINTPLAIN, PRINTPLAINFORM,
        ];
        let all_codes = [
            Null, Set, Method, PRINT, PRINTL, PRINTW, PRINTV, PRINTVL, PRINTVW, PRINTS, PRINTSL,
            PRINTSW, PRINTFORM, PRINTFORML, PRINTFORMW, PRINTFORMS, PRINTFORMSL, PRINTFORMSW,
            PRINTK, PRINTKL, PRINTKW, PRINTVK, PRINTVKL, PRINTVKW, PRINTSK, PRINTSKL, PRINTSKW,
            PRINTFORMK, PRINTFORMKL, PRINTFORMKW, PRINTFORMSK, PRINTFORMSKL, PRINTFORMSKW, PRINTD,
            PRINTDL, PRINTDW, PRINTVD, PRINTVDL, PRINTVDW, PRINTSD, PRINTSDL, PRINTSDW, PRINTFORMD,
            PRINTFORMDL, PRINTFORMDW, PRINTFORMSD, PRINTFORMSDL, PRINTFORMSDW, PRINTSINGLE,
            PRINTSINGLEV, PRINTSINGLES, PRINTSINGLEFORM, PRINTSINGLEFORMS, PRINTSINGLEK,
            PRINTSINGLEVK, PRINTSINGLESK, PRINTSINGLEFORMK, PRINTSINGLEFORMSK, PRINTSINGLED,
            PRINTSINGLEVD, PRINTSINGLESD, PRINTSINGLEFORMD, PRINTSINGLEFORMSD, PRINTC, PRINTLC,
            PRINTFORMC, PRINTFORMLC, PRINTCK, PRINTLCK, PRINTFORMCK, PRINTFORMLCK, PRINTCD,
            PRINTLCD, PRINTFORMCD, PRINTFORMLCD, PRINTDATA, PRINTDATAL, PRINTDATAW, PRINTDATAK,
            PRINTDATAKL, PRINTDATAKW, PRINTDATAD, PRINTDATADL, PRINTDATADW, PRINTBUTTON,
            PRINTBUTTONC, PRINTBUTTONLC, PRINTPLAIN, PRINTPLAINFORM, PRINT_ABL, PRINT_TALENT,
            PRINT_MARK, PRINT_EXP, PRINT_PALAM, PRINT_ITEM, PRINT_SHOPITEM, DRAWLINE, BAR, BARL,
            TIMES, WAIT, INPUT, INPUTS, TINPUT, TINPUTS, TONEINPUT, TONEINPUTS, TWAIT, WAITANYKEY,
            FORCEWAIT, ONEINPUT, ONEINPUTS, CLEARLINE, REUSELASTLINE, AWAIT, UPCHECK, CUPCHECK,
            ADDCHARA, ADDSPCHARA, ADDDEFCHARA, ADDVOIDCHARA, DELCHARA, PUTFORM, QUIT, OUTPUTLOG,
            BEGIN, SAVEGAME, LOADGAME, SAVEDATA, LOADDATA, DELDATA, SAVEGLOBAL, LOADGLOBAL,
            RESETDATA, RESETGLOBAL, SIF, IF, ELSE, ELSEIF, ENDIF, SELECTCASE, CASE, CASEELSE,
            ENDSELECT, REPEAT, REND, FOR, NEXT, WHILE, WEND, DO, LOOP, CONTINUE, BREAK, RETURN,
            RETURNFORM, RETURNF, STRLEN, STRLENFORM, STRLENU, STRLENFORMU, SWAPCHARA, COPYCHARA,
            ADDCOPYCHARA, SPLIT, SETCOLOR, SETCOLORBYNAME, RESETCOLOR, SETBGCOLOR, SETBGCOLORBYNAME,
            RESETBGCOLOR, FONTBOLD, FONTITALIC, FONTREGULAR, SORTCHARA, FONTSTYLE, ALIGNMENT,
            CUSTOMDRAWLINE, DRAWLINEFORM, CLEARTEXTBOX, SETFONT, SWAP, RANDOMIZE, DUMPRAND,
            INITRAND, REDRAW, CALLTRAIN, STOPCALLTRAIN, DOTRAIN, DATA, DATAFORM, ENDDATA, DATALIST,
            ENDLIST, STRDATA, SETBIT, CLEARBIT, INVERTBIT, DELALLCHARA, PICKUPCHARA, VARSET,
            CVARSET, RESET_STAIN, FORCEKANA, SKIPDISP, NOSKIP, ENDNOSKIP, ARRAYSHIFT, ARRAYREMOVE,
            ARRAYSORT, ARRAYCOPY, ARRAYSORTLOCALE, MATCHALL, JUMP, CALL, TRYJUMP, TRYCALL, JUMPFORM,
            CALLFORM, TRYJUMPFORM, TRYCALLFORM, TRYCJUMP, TRYCCALL, TRYCJUMPFORM, TRYCCALLFORM,
            CALLEVENT, CALLF, CALLFORMF, RESTART, QUIT_AND_RESTART, FORCE_QUIT,
            FORCE_QUIT_AND_RESTART, FORCE_BEGIN, TRYCALLF, TRYCALLFORMF, VARI, VARS, UPDATECHECK,
            CALLSHARP, PLAYSOUND, STOPSOUND, PLAYBGM, STOPBGM, SETSOUNDVOLUME, SETBGMVOLUME,
            BITMAP_CACHE_ENABLE, GOTO, TRYGOTO, GOTOFORM, TRYGOTOFORM, TRYCGOTO, TRYCGOTOFORM,
            CATCH, ENDCATCH, TRYCALLLIST, TRYJUMPLIST, TRYGOTOLIST, FUNC, ENDFUNC, DEBUGPRINT,
            DEBUGPRINTL, DEBUGPRINTFORM, DEBUGPRINTFORML, DEBUGCLEAR, ASSERT, THROW, SAVEVAR,
            LOADVAR, SAVECHARA, LOADCHARA, REF, REFBYNAME, HTML_PRINT, HTML_TAGSPLIT, PRINT_IMG,
            PRINT_RECT, PRINT_SPACE, TOOLTIP_SETCOLOR, TOOLTIP_SETDELAY, TOOLTIP_SETDURATION,
            INPUTMOUSEKEY, VARSIZE, GETTIME, POWER, PRINTCPERLINE, SAVENOS, ENCODETOUNI, LLM_CHAT,
            LLM_STREAM, LLM_JSON, LLM_CANCEL, LLM_MEM_ADD, LLM_MEM_SEARCH, LLM_HISTORY_ADD,
            LLM_HISTORY_CLEAR, LLM_HISTORY_POP, LLM_IMAGE, DT_COLUMN_OPTIONS, PRINTN, PRINTVN,
            PRINTSN, PRINTFORMN, PRINTFORMSN, INPUTANY, BINPUT, BINPUTS, ONEBINPUT, ONEBINPUTS,
            SKIPLOG, HTML_PRINT_ISLAND, HTML_PRINT_ISLAND_CLEAR, TOOLTIP_SETFONT,
            TOOLTIP_SETFONTSIZE, TOOLTIP_CUSTOM, TOOLTIP_FORMAT, TOOLTIP_IMG, SETBGIMAGE,
            REMOVEBGIMAGE, CLEARBGIMAGE,
        ];
        for code in all_codes {
            let expected = legacy_print_codes.contains(&code).then(|| {
                let name = code.canonical_name();
                let style = name.trim_end_matches(['L', 'W']).chars().last();
                let column = name.trim_end_matches(['K', 'D']);
                let kind = if name.starts_with("PRINTPLAIN") {
                    PrintKind::Plain
                } else if name.starts_with("PRINTSINGLE") {
                    PrintKind::Single
                } else if column.ends_with("LC") {
                    PrintKind::ColumnLeft
                } else if column.ends_with('C') {
                    PrintKind::ColumnRight
                } else {
                    PrintKind::Normal
                };
                PrintProps {
                    dynamic_form: name.contains("FORMS"),
                    kana: style == Some('K'),
                    default_color: style == Some('D'),
                    kind,
                    newline: name.ends_with(['L', 'W']) && !name.starts_with("PRINTSINGLE"),
                    wait: name.ends_with('W'),
                }
            });
            assert_eq!(code.print_props(), expected, "{code:?}");
        }
    }
}
