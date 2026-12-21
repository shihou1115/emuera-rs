use super::*;
use serde::Deserialize;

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

    pub(crate) const LLM_OPT_IN_CODES: [Self; 12] = [
        Self::LLM_CHAT,
        Self::LLM_STREAM,
        Self::LLM_JSON,
        Self::LLM_CANCEL,
        Self::LLM_MEM_ADD,
        Self::LLM_MEM_DELETE,
        Self::LLM_MEM_CLEAR,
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
            | C::LLM_MEM_DELETE
            | C::LLM_MEM_CLEAR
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
