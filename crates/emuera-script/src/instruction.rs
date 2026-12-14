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

    pub const fn meta(self) -> InstructionMeta {
        instruction_meta(self)
    }

    pub const fn canonical_name(self) -> &'static str {
        self.meta().canonical_name
    }

    pub const fn flags(self) -> InstructionFlags {
        use FunctionCode as C;
        use InstructionFlags as F;

        const MS: F = F::METHOD_SAFE;
        const FC: F = F::FLOW_CONTROL;
        const PT: F = F::PARTIAL;
        const SF: F = F::SIF_FORBIDDEN;
        const DB: F = F::DEBUG_FUNC;
        const FSA: F = F::FORCE_SETARG;
        const EX: F = F::EXTENDED;

        match self {
            C::Null
            | C::PRINTW
            | C::PRINTVW
            | C::PRINTSW
            | C::PRINTFORMW
            | C::PRINTFORMSW
            | C::WAIT
            | C::INPUT
            | C::QUIT
            | C::BEGIN
            | C::SAVEGAME
            | C::LOADGAME
            // C# registers OUTPUTLOG with argb[VOID] and no flags (not METHOD_SAFE).
            | C::OUTPUTLOG => F::NONE,

            C::PRINT
            | C::PRINTL
            | C::PRINTV
            | C::PRINTVL
            | C::PRINTS
            | C::PRINTSL
            | C::PRINTFORM
            | C::PRINTFORML
            | C::PRINTFORMS
            | C::PRINTFORMSL
            | C::PRINTC
            | C::PRINTLC
            | C::PRINTFORMC
            | C::PRINTFORMLC
            | C::PRINT_ABL
            | C::PRINT_TALENT
            | C::PRINT_MARK
            | C::PRINT_EXP
            | C::PRINT_PALAM
            | C::PRINT_ITEM
            | C::PRINT_SHOPITEM
            | C::DRAWLINE
            | C::BAR
            | C::BARL
            | C::TIMES
            | C::UPCHECK
            | C::ADDCHARA
            | C::ADDSPCHARA
            | C::ADDDEFCHARA
            | C::DELCHARA
            | C::PUTFORM => MS,

            C::PRINTN
            | C::PRINTVN
            | C::PRINTSN
            | C::PRINTFORMN
            | C::PRINTFORMSN
            | C::INPUTANY
            | C::BINPUT
            | C::BINPUTS
            | C::ONEBINPUT
            | C::ONEBINPUTS
            | C::PRINTKW
            | C::PRINTVKW
            | C::PRINTSKW
            | C::PRINTFORMKW
            | C::PRINTFORMSKW
            | C::PRINTDW
            | C::PRINTVDW
            | C::PRINTSDW
            | C::PRINTFORMDW
            | C::PRINTFORMSDW
            | C::INPUTS
            | C::TINPUT
            | C::TINPUTS
            | C::TONEINPUT
            | C::TONEINPUTS
            | C::TWAIT
            | C::WAITANYKEY
            | C::FORCEWAIT
            | C::ONEINPUT
            | C::ONEINPUTS
            | C::AWAIT
            | C::LOADDATA
            | C::CALLTRAIN
            | C::STOPCALLTRAIN
            | C::DOTRAIN
            | C::FORCEKANA
            | C::SKIPDISP
            | C::QUIT_AND_RESTART
            | C::FORCE_QUIT
            | C::FORCE_QUIT_AND_RESTART
            | C::FORCE_BEGIN
            | C::UPDATECHECK
            | C::CALLSHARP
            | C::INPUTMOUSEKEY
            | C::LLM_CHAT
            | C::LLM_STREAM
            | C::LLM_JSON
            | C::LLM_CANCEL
            | C::LLM_MEM_ADD
            | C::LLM_MEM_SEARCH
            | C::LLM_HISTORY_ADD
            | C::LLM_HISTORY_CLEAR
            | C::LLM_HISTORY_POP
            | C::LLM_IMAGE => EX,

            C::RETURN | C::JUMP | C::CALL => FC.or(FSA),

            C::RETURNFORM
            | C::TRYJUMP
            | C::TRYCALL
            | C::JUMPFORM
            | C::CALLFORM
            | C::TRYJUMPFORM
            | C::TRYCALLFORM
            | C::CALLEVENT => FC.or(EX).or(FSA),

            C::PRINTDATAW
            | C::PRINTDATAKW
            | C::PRINTDATADW
            | C::TRYCJUMP
            | C::TRYCCALL
            | C::TRYCJUMPFORM
            | C::TRYCCALLFORM
            | C::TRYCALLLIST
            | C::TRYJUMPLIST => FC.or(SF).or(EX).or(FSA),

            C::CONTINUE | C::BREAK | C::RESTART | C::GOTO => MS.or(FC).or(FSA),

            C::SIF | C::IF | C::REPEAT => MS.or(FC).or(SF).or(FSA),

            C::ELSE | C::ELSEIF | C::ENDIF | C::REND => MS.or(FC).or(PT).or(SF).or(FSA),

            C::THROW => MS.or(FC).or(EX),

            C::RETURNF
            | C::CALLF
            | C::CALLFORMF
            | C::TRYCALLF
            | C::TRYCALLFORMF
            | C::TRYGOTO
            | C::GOTOFORM
            | C::TRYGOTOFORM => MS.or(FC).or(EX).or(FSA),

            C::PRINTDATA
            | C::PRINTDATAL
            | C::PRINTDATAK
            | C::PRINTDATAKL
            | C::PRINTDATAD
            | C::PRINTDATADL
            | C::SELECTCASE
            | C::FOR
            | C::WHILE
            | C::DO
            | C::DATALIST
            | C::STRDATA
            | C::NOSKIP
            | C::TRYCGOTO
            | C::TRYCGOTOFORM
            | C::TRYGOTOLIST => MS.or(FC).or(SF).or(EX).or(FSA),

            C::CASE
            | C::CASEELSE
            | C::ENDSELECT
            | C::NEXT
            | C::WEND
            | C::LOOP
            | C::DATA
            | C::DATAFORM
            | C::ENDDATA
            | C::ENDLIST
            | C::ENDNOSKIP
            | C::CATCH
            | C::ENDCATCH
            | C::FUNC
            | C::ENDFUNC => MS.or(FC).or(PT).or(SF).or(EX).or(FSA),

            C::DEBUGPRINT
            | C::DEBUGPRINTL
            | C::DEBUGPRINTFORM
            | C::DEBUGPRINTFORML
            | C::DEBUGCLEAR
            | C::ASSERT => MS.or(EX).or(DB),

            C::Set
            | C::Method
            | C::SKIPLOG
            | C::HTML_PRINT_ISLAND
            | C::HTML_PRINT_ISLAND_CLEAR
            | C::TOOLTIP_SETFONT
            | C::TOOLTIP_SETFONTSIZE
            | C::TOOLTIP_CUSTOM
            | C::TOOLTIP_FORMAT
            | C::TOOLTIP_IMG
            | C::SETBGIMAGE
            | C::REMOVEBGIMAGE
            | C::CLEARBGIMAGE
            | C::PRINTK
            | C::PRINTKL
            | C::PRINTVK
            | C::PRINTVKL
            | C::PRINTSK
            | C::PRINTSKL
            | C::PRINTFORMK
            | C::PRINTFORMKL
            | C::PRINTFORMSK
            | C::PRINTFORMSKL
            | C::PRINTD
            | C::PRINTDL
            | C::PRINTVD
            | C::PRINTVDL
            | C::PRINTSD
            | C::PRINTSDL
            | C::PRINTFORMD
            | C::PRINTFORMDL
            | C::PRINTFORMSD
            | C::PRINTFORMSDL
            | C::PRINTSINGLE
            | C::PRINTSINGLEV
            | C::PRINTSINGLES
            | C::PRINTSINGLEFORM
            | C::PRINTSINGLEFORMS
            | C::PRINTSINGLEK
            | C::PRINTSINGLEVK
            | C::PRINTSINGLESK
            | C::PRINTSINGLEFORMK
            | C::PRINTSINGLEFORMSK
            | C::PRINTSINGLED
            | C::PRINTSINGLEVD
            | C::PRINTSINGLESD
            | C::PRINTSINGLEFORMD
            | C::PRINTSINGLEFORMSD
            | C::PRINTCK
            | C::PRINTLCK
            | C::PRINTFORMCK
            | C::PRINTFORMLCK
            | C::PRINTCD
            | C::PRINTLCD
            | C::PRINTFORMCD
            | C::PRINTFORMLCD
            | C::PRINTBUTTON
            | C::PRINTBUTTONC
            | C::PRINTBUTTONLC
            | C::PRINTPLAIN
            | C::PRINTPLAINFORM
            | C::CLEARLINE
            | C::REUSELASTLINE
            | C::CUPCHECK
            | C::ADDVOIDCHARA
            | C::SAVEDATA
            | C::DELDATA
            | C::SAVEGLOBAL
            | C::LOADGLOBAL
            | C::RESETDATA
            | C::RESETGLOBAL
            | C::STRLEN
            | C::STRLENFORM
            | C::STRLENU
            | C::STRLENFORMU
            | C::SWAPCHARA
            | C::COPYCHARA
            | C::ADDCOPYCHARA
            | C::SPLIT
            | C::SETCOLOR
            | C::SETCOLORBYNAME
            | C::RESETCOLOR
            | C::SETBGCOLOR
            | C::SETBGCOLORBYNAME
            | C::RESETBGCOLOR
            | C::FONTBOLD
            | C::FONTITALIC
            | C::FONTREGULAR
            | C::SORTCHARA
            | C::FONTSTYLE
            | C::ALIGNMENT
            | C::CUSTOMDRAWLINE
            | C::DRAWLINEFORM
            | C::CLEARTEXTBOX
            | C::SETFONT
            | C::SWAP
            | C::RANDOMIZE
            | C::DUMPRAND
            | C::INITRAND
            | C::REDRAW
            | C::SETBIT
            | C::CLEARBIT
            | C::INVERTBIT
            | C::DELALLCHARA
            | C::PICKUPCHARA
            | C::VARSET
            | C::CVARSET
            | C::RESET_STAIN
            | C::ARRAYSHIFT
            | C::ARRAYREMOVE
            | C::ARRAYSORT
            | C::ARRAYSORTLOCALE
            | C::MATCHALL
            | C::ARRAYCOPY
            | C::VARI
            | C::VARS
            | C::PLAYSOUND
            | C::STOPSOUND
            | C::PLAYBGM
            | C::STOPBGM
            | C::SETSOUNDVOLUME
            | C::SETBGMVOLUME
            | C::BITMAP_CACHE_ENABLE
            | C::SAVEVAR
            | C::LOADVAR
            | C::SAVECHARA
            | C::LOADCHARA
            | C::REF
            | C::REFBYNAME
            | C::HTML_PRINT
            | C::HTML_TAGSPLIT
            | C::PRINT_IMG
            | C::PRINT_RECT
            | C::PRINT_SPACE
            | C::TOOLTIP_SETCOLOR
            | C::TOOLTIP_SETDELAY
            | C::TOOLTIP_SETDURATION
            | C::VARSIZE
            | C::GETTIME
            | C::POWER
            | C::PRINTCPERLINE
            | C::SAVENOS
            | C::ENCODETOUNI
            | C::DT_COLUMN_OPTIONS => MS.or(EX),
        }
    }

    pub const fn arg_kind(self) -> ArgKind {
        self.meta().arg_kind
    }

    pub const fn is_method_safe(self) -> bool {
        self.flags().contains(InstructionFlags::METHOD_SAFE)
    }

    pub const fn is_flow_control(self) -> bool {
        self.flags().contains(InstructionFlags::FLOW_CONTROL)
    }

    pub const fn is_wait_input(self) -> bool {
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

    pub const fn is_partial(self) -> bool {
        self.flags().contains(InstructionFlags::PARTIAL)
    }

    pub const fn is_sif_forbidden(self) -> bool {
        self.flags().contains(InstructionFlags::SIF_FORBIDDEN)
    }

    pub const fn is_debug(self) -> bool {
        matches!(
            self,
            Self::DEBUGPRINT
                | Self::DEBUGPRINTL
                | Self::DEBUGPRINTFORM
                | Self::DEBUGPRINTFORML
                | Self::DEBUGCLEAR
                | Self::ASSERT
        )
    }

    pub const fn is_force_set_arg(self) -> bool {
        self.flags().contains(InstructionFlags::FORCE_SETARG)
    }

    /// C# `IS_PRINT` instructions other than the PRINTDATA and INPUT families: Process skips
    /// them outright while skipPrint is on (their arguments are not evaluated).
    pub fn is_skipped_while_skipping_print(self) -> bool {
        use FunctionCode as C;
        matches!(
            self,
            C::PRINT | C::PRINTL | C::PRINTW | C::PRINTV | C::PRINTVL | C::PRINTVW
                | C::PRINTS | C::PRINTSL | C::PRINTSW
                | C::PRINTFORM | C::PRINTFORML | C::PRINTFORMW
                | C::PRINTFORMS | C::PRINTFORMSL | C::PRINTFORMSW
                | C::PRINTK | C::PRINTKL | C::PRINTKW | C::PRINTVK | C::PRINTVKL | C::PRINTVKW
                | C::PRINTSK | C::PRINTSKL | C::PRINTSKW
                | C::PRINTFORMK | C::PRINTFORMKL | C::PRINTFORMKW
                | C::PRINTFORMSK | C::PRINTFORMSKL | C::PRINTFORMSKW
                | C::PRINTD | C::PRINTDL | C::PRINTDW | C::PRINTVD | C::PRINTVDL | C::PRINTVDW
                | C::PRINTSD | C::PRINTSDL | C::PRINTSDW
                | C::PRINTFORMD | C::PRINTFORMDL | C::PRINTFORMDW
                | C::PRINTFORMSD | C::PRINTFORMSDL | C::PRINTFORMSDW
                | C::PRINTSINGLE | C::PRINTSINGLEV | C::PRINTSINGLES
                | C::PRINTSINGLEFORM | C::PRINTSINGLEFORMS
                | C::PRINTSINGLEK | C::PRINTSINGLEVK | C::PRINTSINGLESK
                | C::PRINTSINGLEFORMK | C::PRINTSINGLEFORMSK
                | C::PRINTSINGLED | C::PRINTSINGLEVD | C::PRINTSINGLESD
                | C::PRINTSINGLEFORMD | C::PRINTSINGLEFORMSD
                | C::PRINTC | C::PRINTLC | C::PRINTFORMC | C::PRINTFORMLC
                | C::PRINTCK | C::PRINTLCK | C::PRINTFORMCK | C::PRINTFORMLCK
                | C::PRINTCD | C::PRINTLCD | C::PRINTFORMCD | C::PRINTFORMLCD
                | C::BAR | C::BARL
                | C::WAIT | C::FORCEWAIT | C::WAITANYKEY | C::TWAIT
                | C::CLEARLINE | C::REUSELASTLINE
        )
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
        c if c.is_try_c() => "CATCH",
        FunctionCode::CATCH => "ENDCATCH",
        c if c.is_try_list() => "ENDFUNC",
        _ => "END",
    }
}

pub const fn instruction_meta(code: FunctionCode) -> InstructionMeta {
    use ArgKind as A;
    use FunctionCode as C;

    let (canonical_name, arg_kind) = match code {
        C::Null => ("", A::Void),
        C::Set => ("SET", A::SpSet),
        C::Method => ("METHOD", A::SpMethod),

        C::PRINT => ("PRINT", A::StrRaw),
        C::PRINTL => ("PRINTL", A::StrRaw),
        C::PRINTW => ("PRINTW", A::StrRaw),
        C::PRINTV => ("PRINTV", A::SpPrintV),
        C::PRINTVL => ("PRINTVL", A::SpPrintV),
        C::PRINTVW => ("PRINTVW", A::SpPrintV),
        C::PRINTS => ("PRINTS", A::StrExpression),
        C::PRINTSL => ("PRINTSL", A::StrExpression),
        C::PRINTSW => ("PRINTSW", A::StrExpression),
        C::PRINTFORM => ("PRINTFORM", A::FormStr),
        C::PRINTFORML => ("PRINTFORML", A::FormStr),
        C::PRINTFORMW => ("PRINTFORMW", A::FormStr),
        C::PRINTN => ("PRINTN", A::StrRaw),
        C::PRINTVN => ("PRINTVN", A::SpPrintV),
        C::PRINTSN => ("PRINTSN", A::StrExpression),
        C::PRINTFORMN => ("PRINTFORMN", A::FormStr),
        C::PRINTFORMSN => ("PRINTFORMSN", A::StrExpression),
        C::INPUTANY => ("INPUTANY", A::Void),
        C::BINPUT => ("BINPUT", A::SpInput),
        C::BINPUTS => ("BINPUTS", A::SpInputS),
        C::ONEBINPUT => ("ONEBINPUT", A::SpInput),
        C::ONEBINPUTS => ("ONEBINPUTS", A::SpInputS),
        C::SKIPLOG => ("SKIPLOG", A::IntExpression),
        C::HTML_PRINT_ISLAND => ("HTML_PRINT_ISLAND", A::SpHtmlPrint),
        C::HTML_PRINT_ISLAND_CLEAR => ("HTML_PRINT_ISLAND_CLEAR", A::IntExpressionNullable),
        C::TOOLTIP_SETFONT => ("TOOLTIP_SETFONT", A::StrExpression),
        C::TOOLTIP_SETFONTSIZE => ("TOOLTIP_SETFONTSIZE", A::IntExpression),
        C::TOOLTIP_CUSTOM => ("TOOLTIP_CUSTOM", A::IntExpression),
        C::TOOLTIP_FORMAT => ("TOOLTIP_FORMAT", A::IntExpression),
        C::TOOLTIP_IMG => ("TOOLTIP_IMG", A::IntExpression),
        C::SETBGIMAGE => ("SETBGIMAGE", A::SpSetBgImage),
        C::REMOVEBGIMAGE => ("REMOVEBGIMAGE", A::SpRemoveBgImage),
        C::CLEARBGIMAGE => ("CLEARBGIMAGE", A::Void),
        C::PRINTFORMS => ("PRINTFORMS", A::StrExpression),
        C::PRINTFORMSL => ("PRINTFORMSL", A::StrExpression),
        C::PRINTFORMSW => ("PRINTFORMSW", A::StrExpression),

        C::PRINTK => ("PRINTK", A::StrRaw),
        C::PRINTKL => ("PRINTKL", A::StrRaw),
        C::PRINTKW => ("PRINTKW", A::StrRaw),
        C::PRINTVK => ("PRINTVK", A::SpPrintV),
        C::PRINTVKL => ("PRINTVKL", A::SpPrintV),
        C::PRINTVKW => ("PRINTVKW", A::SpPrintV),
        C::PRINTSK => ("PRINTSK", A::StrExpression),
        C::PRINTSKL => ("PRINTSKL", A::StrExpression),
        C::PRINTSKW => ("PRINTSKW", A::StrExpression),
        C::PRINTFORMK => ("PRINTFORMK", A::FormStr),
        C::PRINTFORMKL => ("PRINTFORMKL", A::FormStr),
        C::PRINTFORMKW => ("PRINTFORMKW", A::FormStr),
        C::PRINTFORMSK => ("PRINTFORMSK", A::StrExpression),
        C::PRINTFORMSKL => ("PRINTFORMSKL", A::StrExpression),
        C::PRINTFORMSKW => ("PRINTFORMSKW", A::StrExpression),

        C::PRINTD => ("PRINTD", A::StrRaw),
        C::PRINTDL => ("PRINTDL", A::StrRaw),
        C::PRINTDW => ("PRINTDW", A::StrRaw),
        C::PRINTVD => ("PRINTVD", A::SpPrintV),
        C::PRINTVDL => ("PRINTVDL", A::SpPrintV),
        C::PRINTVDW => ("PRINTVDW", A::SpPrintV),
        C::PRINTSD => ("PRINTSD", A::StrExpression),
        C::PRINTSDL => ("PRINTSDL", A::StrExpression),
        C::PRINTSDW => ("PRINTSDW", A::StrExpression),
        C::PRINTFORMD => ("PRINTFORMD", A::FormStr),
        C::PRINTFORMDL => ("PRINTFORMDL", A::FormStr),
        C::PRINTFORMDW => ("PRINTFORMDW", A::FormStr),
        C::PRINTFORMSD => ("PRINTFORMSD", A::StrExpression),
        C::PRINTFORMSDL => ("PRINTFORMSDL", A::StrExpression),
        C::PRINTFORMSDW => ("PRINTFORMSDW", A::StrExpression),

        C::PRINTSINGLE => ("PRINTSINGLE", A::StrRaw),
        C::PRINTSINGLEV => ("PRINTSINGLEV", A::SpPrintV),
        C::PRINTSINGLES => ("PRINTSINGLES", A::StrExpression),
        C::PRINTSINGLEFORM => ("PRINTSINGLEFORM", A::FormStr),
        C::PRINTSINGLEFORMS => ("PRINTSINGLEFORMS", A::StrExpression),
        C::PRINTSINGLEK => ("PRINTSINGLEK", A::StrRaw),
        C::PRINTSINGLEVK => ("PRINTSINGLEVK", A::SpPrintV),
        C::PRINTSINGLESK => ("PRINTSINGLESK", A::StrExpression),
        C::PRINTSINGLEFORMK => ("PRINTSINGLEFORMK", A::FormStr),
        C::PRINTSINGLEFORMSK => ("PRINTSINGLEFORMSK", A::StrExpression),
        C::PRINTSINGLED => ("PRINTSINGLED", A::StrRaw),
        C::PRINTSINGLEVD => ("PRINTSINGLEVD", A::SpPrintV),
        C::PRINTSINGLESD => ("PRINTSINGLESD", A::StrExpression),
        C::PRINTSINGLEFORMD => ("PRINTSINGLEFORMD", A::FormStr),
        C::PRINTSINGLEFORMSD => ("PRINTSINGLEFORMSD", A::StrExpression),

        C::PRINTC => ("PRINTC", A::StrRaw),
        C::PRINTLC => ("PRINTLC", A::StrRaw),
        C::PRINTFORMC => ("PRINTFORMC", A::FormStr),
        C::PRINTFORMLC => ("PRINTFORMLC", A::FormStr),
        C::PRINTCK => ("PRINTCK", A::StrRaw),
        C::PRINTLCK => ("PRINTLCK", A::StrRaw),
        C::PRINTFORMCK => ("PRINTFORMCK", A::FormStr),
        C::PRINTFORMLCK => ("PRINTFORMLCK", A::FormStr),
        C::PRINTCD => ("PRINTCD", A::StrRaw),
        C::PRINTLCD => ("PRINTLCD", A::StrRaw),
        C::PRINTFORMCD => ("PRINTFORMCD", A::FormStr),
        C::PRINTFORMLCD => ("PRINTFORMLCD", A::FormStr),

        C::PRINTDATA => ("PRINTDATA", A::SpPrintData),
        C::PRINTDATAL => ("PRINTDATAL", A::SpPrintData),
        C::PRINTDATAW => ("PRINTDATAW", A::SpPrintData),
        C::PRINTDATAK => ("PRINTDATAK", A::SpPrintData),
        C::PRINTDATAKL => ("PRINTDATAKL", A::SpPrintData),
        C::PRINTDATAKW => ("PRINTDATAKW", A::SpPrintData),
        C::PRINTDATAD => ("PRINTDATAD", A::SpPrintData),
        C::PRINTDATADL => ("PRINTDATADL", A::SpPrintData),
        C::PRINTDATADW => ("PRINTDATADW", A::SpPrintData),

        C::PRINTBUTTON => ("PRINTBUTTON", A::SpPrintButton),
        C::PRINTBUTTONC => ("PRINTBUTTONC", A::SpPrintButton),
        C::PRINTBUTTONLC => ("PRINTBUTTONLC", A::SpPrintButton),
        C::PRINTPLAIN => ("PRINTPLAIN", A::StrRaw),
        C::PRINTPLAINFORM => ("PRINTPLAINFORM", A::FormStr),
        C::PRINT_ABL => ("PRINT_ABL", A::IntExpression),
        C::PRINT_TALENT => ("PRINT_TALENT", A::IntExpression),
        C::PRINT_MARK => ("PRINT_MARK", A::IntExpression),
        C::PRINT_EXP => ("PRINT_EXP", A::IntExpression),
        C::PRINT_PALAM => ("PRINT_PALAM", A::IntExpression),
        C::PRINT_ITEM => ("PRINT_ITEM", A::Void),
        C::PRINT_SHOPITEM => ("PRINT_SHOPITEM", A::Void),
        C::DRAWLINE => ("DRAWLINE", A::Void),
        C::BAR => ("BAR", A::SpBar),
        C::BARL => ("BARL", A::SpBar),
        C::TIMES => ("TIMES", A::SpTimes),
        C::WAIT => ("WAIT", A::Void),
        C::INPUT => ("INPUT", A::SpInput),
        C::INPUTS => ("INPUTS", A::SpInputS),
        C::TINPUT => ("TINPUT", A::SpTInput),
        C::TINPUTS => ("TINPUTS", A::SpTInputS),
        C::TONEINPUT => ("TONEINPUT", A::SpTInput),
        C::TONEINPUTS => ("TONEINPUTS", A::SpTInputS),
        C::TWAIT => ("TWAIT", A::SpTWait),
        C::WAITANYKEY => ("WAITANYKEY", A::Void),
        C::FORCEWAIT => ("FORCEWAIT", A::Void),
        C::ONEINPUT => ("ONEINPUT", A::SpInput),
        C::ONEINPUTS => ("ONEINPUTS", A::SpInputS),
        C::CLEARLINE => ("CLEARLINE", A::IntExpression),
        C::REUSELASTLINE => ("REUSELASTLINE", A::FormStrNullable),
        C::AWAIT => ("AWAIT", A::IntExpressionNullable),
        C::UPCHECK => ("UPCHECK", A::Void),
        C::CUPCHECK => ("CUPCHECK", A::IntExpression),
        C::ADDCHARA => ("ADDCHARA", A::IntAny),
        C::ADDSPCHARA => ("ADDSPCHARA", A::IntAny),
        C::ADDDEFCHARA => ("ADDDEFCHARA", A::Void),
        C::ADDVOIDCHARA => ("ADDVOIDCHARA", A::Void),
        C::DELCHARA => ("DELCHARA", A::IntAny),
        C::PUTFORM => ("PUTFORM", A::FormStrNullable),
        C::QUIT => ("QUIT", A::Void),
        C::OUTPUTLOG => ("OUTPUTLOG", A::SpOutputLog),
        C::BEGIN => ("BEGIN", A::StrRaw),
        C::SAVEGAME => ("SAVEGAME", A::Void),
        C::LOADGAME => ("LOADGAME", A::Void),
        C::SAVEDATA => ("SAVEDATA", A::SpSaveData),
        C::LOADDATA => ("LOADDATA", A::IntExpression),
        C::DELDATA => ("DELDATA", A::IntExpression),
        C::SAVEGLOBAL => ("SAVEGLOBAL", A::Void),
        C::LOADGLOBAL => ("LOADGLOBAL", A::Void),
        C::RESETDATA => ("RESETDATA", A::Void),
        C::RESETGLOBAL => ("RESETGLOBAL", A::Void),

        // Flow control & blocks
        C::SIF => ("SIF", A::IntExpression),
        C::IF => ("IF", A::IntExpression),
        C::ELSE => ("ELSE", A::Void),
        C::ELSEIF => ("ELSEIF", A::IntExpression),
        C::ENDIF => ("ENDIF", A::Void),
        C::SELECTCASE => ("SELECTCASE", A::SelectCase),
        C::CASE => ("CASE", A::Case),
        C::CASEELSE => ("CASEELSE", A::Void),
        C::ENDSELECT => ("ENDSELECT", A::Void),
        C::REPEAT => ("REPEAT", A::IntExpression),
        C::REND => ("REND", A::Void),
        C::FOR => ("FOR", A::SpForNext),
        C::NEXT => ("NEXT", A::Void),
        C::WHILE => ("WHILE", A::IntExpression),
        C::WEND => ("WEND", A::Void),
        C::DO => ("DO", A::Void),
        C::LOOP => ("LOOP", A::IntExpression),
        C::CONTINUE => ("CONTINUE", A::Void),
        C::BREAK => ("BREAK", A::Void),
        C::RETURN => ("RETURN", A::SpReturn),
        C::RETURNFORM => ("RETURNFORM", A::SpReturnForm),
        C::RETURNF => ("RETURNF", A::SpReturnF),

        // C# STRLEN_Instruction uses STR_NULLABLE: the raw text, quotes included.
        C::STRLEN => ("STRLEN", A::StrRaw),
        C::STRLENFORM => ("STRLENFORM", A::FormStrNullable),
        C::STRLENU => ("STRLENU", A::StrRaw),
        C::STRLENFORMU => ("STRLENFORMU", A::FormStrNullable),
        C::SWAPCHARA => ("SWAPCHARA", A::IntAny),
        C::COPYCHARA => ("COPYCHARA", A::IntAny),
        C::ADDCOPYCHARA => ("ADDCOPYCHARA", A::IntAny),
        C::SPLIT => ("SPLIT", A::SpSplit),
        C::SETCOLOR => ("SETCOLOR", A::SpColor),
        C::SETCOLORBYNAME => ("SETCOLORBYNAME", A::SpColorByName),
        C::RESETCOLOR => ("RESETCOLOR", A::Void),
        C::SETBGCOLOR => ("SETBGCOLOR", A::SpColor),
        C::SETBGCOLORBYNAME => ("SETBGCOLORBYNAME", A::SpColorByName),
        C::RESETBGCOLOR => ("RESETBGCOLOR", A::Void),
        C::FONTBOLD => ("FONTBOLD", A::Void),
        C::FONTITALIC => ("FONTITALIC", A::Void),
        C::FONTREGULAR => ("FONTREGULAR", A::Void),
        C::SORTCHARA => ("SORTCHARA", A::SpSortChara),
        C::FONTSTYLE => ("FONTSTYLE", A::IntExpressionNullable),
        C::ALIGNMENT => ("ALIGNMENT", A::SpAlignment),
        C::CUSTOMDRAWLINE => ("CUSTOMDRAWLINE", A::StrRaw),
        C::DRAWLINEFORM => ("DRAWLINEFORM", A::FormStrNullable),
        C::CLEARTEXTBOX => ("CLEARTEXTBOX", A::Void),
        C::SETFONT => ("SETFONT", A::StrExpressionNullable),
        C::SWAP => ("SWAP", A::SpSwap),
        C::RANDOMIZE => ("RANDOMIZE", A::IntExpressionNullable),
        C::DUMPRAND => ("DUMPRAND", A::Void),
        C::INITRAND => ("INITRAND", A::Void),
        C::REDRAW => ("REDRAW", A::IntExpression),
        C::CALLTRAIN => ("CALLTRAIN", A::IntExpression),
        C::STOPCALLTRAIN => ("STOPCALLTRAIN", A::Void),
        C::DOTRAIN => ("DOTRAIN", A::IntExpression),

        C::DATA => ("DATA", A::StrRaw),
        C::DATAFORM => ("DATAFORM", A::FormStrNullable),
        C::ENDDATA => ("ENDDATA", A::Void),
        C::DATALIST => ("DATALIST", A::Void),
        C::ENDLIST => ("ENDLIST", A::Void),
        C::STRDATA => ("STRDATA", A::SpStrData),

        C::SETBIT => ("SETBIT", A::SpBit),
        C::CLEARBIT => ("CLEARBIT", A::SpBit),
        C::INVERTBIT => ("INVERTBIT", A::SpBit),
        C::DELALLCHARA => ("DELALLCHARA", A::Void),
        C::PICKUPCHARA => ("PICKUPCHARA", A::IntAny),
        C::VARSET => ("VARSET", A::SpVarSet),
        C::CVARSET => ("CVARSET", A::SpCVarSet),
        C::RESET_STAIN => ("RESET_STAIN", A::IntExpression),
        C::FORCEKANA => ("FORCEKANA", A::IntExpression),
        C::SKIPDISP => ("SKIPDISP", A::IntExpression),
        C::NOSKIP => ("NOSKIP", A::Void),
        C::ENDNOSKIP => ("ENDNOSKIP", A::Void),
        C::ARRAYSHIFT => ("ARRAYSHIFT", A::SpArrayShift),
        C::ARRAYREMOVE => ("ARRAYREMOVE", A::SpArrayRemove),
        C::ARRAYSORT => ("ARRAYSORT", A::SpArraySort),
        C::ARRAYSORTLOCALE => ("ARRAYSORTLOCALE", A::SpArraySortLocale),
        C::MATCHALL => ("MATCHALL", A::SpMatchAll),
        C::ARRAYCOPY => ("ARRAYCOPY", A::SpArrayCopy),

        C::JUMP => ("JUMP", A::SpJump),
        C::CALL => ("CALL", A::SpCall),
        C::TRYJUMP => ("TRYJUMP", A::SpJump),
        C::TRYCALL => ("TRYCALL", A::SpCall),
        C::JUMPFORM => ("JUMPFORM", A::SpJumpForm),
        C::CALLFORM => ("CALLFORM", A::SpCallForm),
        C::TRYJUMPFORM => ("TRYJUMPFORM", A::SpJumpForm),
        C::TRYCALLFORM => ("TRYCALLFORM", A::SpCallForm),
        C::TRYCJUMP => ("TRYCJUMP", A::SpJump),
        C::TRYCCALL => ("TRYCCALL", A::SpCall),
        C::TRYCJUMPFORM => ("TRYCJUMPFORM", A::SpJumpForm),
        C::TRYCCALLFORM => ("TRYCCALLFORM", A::SpCallForm),
        C::CALLEVENT => ("CALLEVENT", A::SpCallEvent),
        C::CALLF => ("CALLF", A::SpCallF),
        C::CALLFORMF => ("CALLFORMF", A::SpCallFormF),
        C::RESTART => ("RESTART", A::Void),
        C::QUIT_AND_RESTART => ("QUIT_AND_RESTART", A::Void),
        C::FORCE_QUIT => ("FORCE_QUIT", A::Void),
        C::FORCE_QUIT_AND_RESTART => ("FORCE_QUIT_AND_RESTART", A::Void),
        C::FORCE_BEGIN => ("FORCE_BEGIN", A::StrRaw),
        C::TRYCALLF => ("TRYCALLF", A::SpCallF),
        C::TRYCALLFORMF => ("TRYCALLFORMF", A::SpCallFormF),
        // VARI/VARS register a function-local DYNAMIC variable at load time (erb_loader); the
        // statement itself does nothing at run time.
        C::VARI => ("VARI", A::StrRaw),
        C::VARS => ("VARS", A::StrRaw),
        C::UPDATECHECK => ("UPDATECHECK", A::Void),
        C::CALLSHARP => ("CALLSHARP", A::StrRaw),
        C::PLAYSOUND => ("PLAYSOUND", A::SpOutputLog),
        C::STOPSOUND => ("STOPSOUND", A::Void),
        C::PLAYBGM => ("PLAYBGM", A::StrExpression),
        C::STOPBGM => ("STOPBGM", A::Void),
        C::SETSOUNDVOLUME => ("SETSOUNDVOLUME", A::IntExpression),
        C::SETBGMVOLUME => ("SETBGMVOLUME", A::IntExpression),
        // Text bitmap caching is a WinForms rendering detail; accepted and ignored.
        C::BITMAP_CACHE_ENABLE => ("BITMAP_CACHE_ENABLE", A::IntExpression),
        C::GOTO => ("GOTO", A::SpGoto),
        C::TRYGOTO => ("TRYGOTO", A::SpGoto),
        C::GOTOFORM => ("GOTOFORM", A::SpGotoForm),
        C::TRYGOTOFORM => ("TRYGOTOFORM", A::SpGotoForm),
        C::TRYCGOTO => ("TRYCGOTO", A::SpGoto),
        C::TRYCGOTOFORM => ("TRYCGOTOFORM", A::SpGotoForm),
        C::CATCH => ("CATCH", A::Void),
        C::ENDCATCH => ("ENDCATCH", A::Void),
        C::TRYCALLLIST => ("TRYCALLLIST", A::Void),
        C::TRYJUMPLIST => ("TRYJUMPLIST", A::Void),
        C::TRYGOTOLIST => ("TRYGOTOLIST", A::Void),
        C::FUNC => ("FUNC", A::SpFunc),
        C::ENDFUNC => ("ENDFUNC", A::Void),

        C::DEBUGPRINT => ("DEBUGPRINT", A::StrRaw),
        C::DEBUGPRINTL => ("DEBUGPRINTL", A::StrRaw),
        C::DEBUGPRINTFORM => ("DEBUGPRINTFORM", A::FormStrNullable),
        C::DEBUGPRINTFORML => ("DEBUGPRINTFORML", A::FormStrNullable),
        C::DEBUGCLEAR => ("DEBUGCLEAR", A::Void),
        C::ASSERT => ("ASSERT", A::IntExpression),
        C::THROW => ("THROW", A::FormStrNullable),
        C::SAVEVAR => ("SAVEVAR", A::SpSaveVar),
        C::LOADVAR => ("LOADVAR", A::StrExpression),
        C::SAVECHARA => ("SAVECHARA", A::SpSaveChara),
        C::LOADCHARA => ("LOADCHARA", A::StrExpression),
        C::REF => ("REF", A::SpRef),
        C::REFBYNAME => ("REFBYNAME", A::SpRefByName),
        C::HTML_PRINT => ("HTML_PRINT", A::SpHtmlPrint),
        C::HTML_TAGSPLIT => ("HTML_TAGSPLIT", A::SpHtmlTagSplit),
        C::PRINT_IMG => ("PRINT_IMG", A::SpPrintImg),
        C::PRINT_RECT => ("PRINT_RECT", A::SpPrintRect),
        C::PRINT_SPACE => ("PRINT_SPACE", A::IntExpression),
        C::TOOLTIP_SETCOLOR => ("TOOLTIP_SETCOLOR", A::SpTooltipColor),
        C::TOOLTIP_SETDELAY => ("TOOLTIP_SETDELAY", A::IntExpression),
        C::TOOLTIP_SETDURATION => ("TOOLTIP_SETDURATION", A::IntExpression),
        C::INPUTMOUSEKEY => ("INPUTMOUSEKEY", A::IntExpressionNullable),
        C::VARSIZE => ("VARSIZE", A::SpVarSize),
        C::GETTIME => ("GETTIME", A::Void),
        C::POWER => ("POWER", A::SpPower),
        C::PRINTCPERLINE => ("PRINTCPERLINE", A::SpGetInt),
        C::SAVENOS => ("SAVENOS", A::SpGetInt),
        C::ENCODETOUNI => ("ENCODETOUNI", A::FormStrNullable),
        C::LLM_CHAT => ("LLM_CHAT", A::SpLlm),
        C::LLM_STREAM => ("LLM_STREAM", A::SpLlm),
        C::LLM_JSON => ("LLM_JSON", A::SpLlm),
        C::LLM_CANCEL => ("LLM_CANCEL", A::Void),
        C::DT_COLUMN_OPTIONS => ("DT_COLUMN_OPTIONS", A::SpDtColumnOptions),
        C::LLM_MEM_ADD => ("LLM_MEM_ADD", A::SpLlm),
        C::LLM_MEM_SEARCH => ("LLM_MEM_SEARCH", A::SpLlm),
        C::LLM_HISTORY_ADD => ("LLM_HISTORY_ADD", A::SpLlm),
        C::LLM_HISTORY_CLEAR => ("LLM_HISTORY_CLEAR", A::SpLlm),
        C::LLM_HISTORY_POP => ("LLM_HISTORY_POP", A::SpLlm),
        C::LLM_IMAGE => ("LLM_IMAGE", A::SpLlm),
    };

    InstructionMeta {
        code,
        canonical_name,
        flags: code.flags(),
        arg_kind,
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

    #[test]
    fn flags_and_is_debug_match_instruction_meta_for_all_codes() {
        let codes: Vec<_> = (0u16..).map_while(FunctionCode::from_index).collect();
        assert!(codes.len() > 200);
        for &code in &codes {
            let meta = instruction_meta(code);
            assert_eq!(code.flags(), meta.flags, "{code:?}");
            assert_eq!(
                code.is_debug(),
                code.flags().contains(InstructionFlags::DEBUG_FUNC),
                "{code:?}"
            );
            assert_eq!(
                code.is_method_safe(),
                code.flags().contains(InstructionFlags::METHOD_SAFE),
                "{code:?}"
            );
            assert_eq!(
                code.is_flow_control(),
                code.flags().contains(InstructionFlags::FLOW_CONTROL),
                "{code:?}"
            );
            assert_eq!(
                code.is_partial(),
                code.flags().contains(InstructionFlags::PARTIAL),
                "{code:?}"
            );
            assert_eq!(
                code.is_sif_forbidden(),
                code.flags().contains(InstructionFlags::SIF_FORBIDDEN),
                "{code:?}"
            );
            assert_eq!(
                code.is_force_set_arg(),
                code.flags().contains(InstructionFlags::FORCE_SETARG),
                "{code:?}"
            );
        }
    }
}
