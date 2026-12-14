use crate::instruction::FunctionCode;
use crate::methods::id::{BUILTIN_METHODS, BuiltinMethodId};
use crate::value::{Value, ValueType};
use emuera_core::{Config, DefineMacro, EmueraError, MacroProvider, ScriptPosition};
use emuera_data::{ConstantData, UserDefinedVarDef, VariableCode, VariableData};
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

const BAD_SYMBOL_AS_IDENTIFIER: &[char] = &[
    '+', '-', '*', '/', '%', '=', '!', '<', '>', '|', '&', '^', '~', ' ', '　', '\t', '"', '(',
    ')', '{', '}', '[', ']', ',', '.', ':', '\\', '@', '$', '#', '?', ';', '\'',
];

const RESERVED_WORDS: &[&str] = &[
    "IS",
    "TO",
    "INT",
    "STR",
    "REFFUNC",
    "STATIC",
    "DYNAMIC",
    "GLOBAL",
    "PRIVATE",
    "SAVEDATA",
    "CHARADATA",
    "REF",
    "__DEBUG__",
    "__SKIP__",
    "_",
];

/// Every built-in instruction name registered in `FunctionIdentifier.cs` + `BuiltInFunctionCode.cs`.
const BUILTIN_INSTRUCTIONS: &[&str] = &[
    "SET",
    "PRINT",
    "PRINTL",
    "PRINTW",
    "PRINTV",
    "PRINTVL",
    "PRINTVW",
    "PRINTS",
    "PRINTSL",
    "PRINTSW",
    "PRINTFORM",
    "PRINTFORML",
    "PRINTFORMW",
    "PRINTN",
    "PRINTVN",
    "PRINTSN",
    "PRINTFORMN",
    "PRINTFORMSN",
    "INPUTANY",
    "BINPUT",
    "BINPUTS",
    "ONEBINPUT",
    "ONEBINPUTS",
    "SKIPLOG",
    "HTML_PRINT_ISLAND",
    "HTML_PRINT_ISLAND_CLEAR",
    "TOOLTIP_SETFONT",
    "TOOLTIP_SETFONTSIZE",
    "TOOLTIP_CUSTOM",
    "TOOLTIP_FORMAT",
    "TOOLTIP_IMG",
    "SETBGIMAGE",
    "REMOVEBGIMAGE",
    "CLEARBGIMAGE",
    "PRINTFORMS",
    "PRINTFORMSL",
    "PRINTFORMSW",
    "PRINTK",
    "PRINTKL",
    "PRINTKW",
    "PRINTVK",
    "PRINTVKL",
    "PRINTVKW",
    "PRINTSK",
    "PRINTSKL",
    "PRINTSKW",
    "PRINTFORMK",
    "PRINTFORMKL",
    "PRINTFORMKW",
    "PRINTFORMSK",
    "PRINTFORMSKL",
    "PRINTFORMSKW",
    "PRINTD",
    "PRINTDL",
    "PRINTDW",
    "PRINTVD",
    "PRINTVDL",
    "PRINTVDW",
    "PRINTSD",
    "PRINTSDL",
    "PRINTSDW",
    "PRINTFORMD",
    "PRINTFORMDL",
    "PRINTFORMDW",
    "PRINTFORMSD",
    "PRINTFORMSDL",
    "PRINTFORMSDW",
    "PRINTSINGLE",
    "PRINTSINGLEV",
    "PRINTSINGLES",
    "PRINTSINGLEFORM",
    "PRINTSINGLEFORMS",
    "PRINTSINGLEK",
    "PRINTSINGLEVK",
    "PRINTSINGLESK",
    "PRINTSINGLEFORMK",
    "PRINTSINGLEFORMSK",
    "PRINTSINGLED",
    "PRINTSINGLEVD",
    "PRINTSINGLESD",
    "PRINTSINGLEFORMD",
    "PRINTSINGLEFORMSD",
    "PRINTC",
    "PRINTLC",
    "PRINTFORMC",
    "PRINTFORMLC",
    "PRINTCK",
    "PRINTLCK",
    "PRINTFORMCK",
    "PRINTFORMLCK",
    "PRINTCD",
    "PRINTLCD",
    "PRINTFORMCD",
    "PRINTFORMLCD",
    "PRINTDATA",
    "PRINTDATAL",
    "PRINTDATAW",
    "PRINTDATAK",
    "PRINTDATAKL",
    "PRINTDATAKW",
    "PRINTDATAD",
    "PRINTDATADL",
    "PRINTDATADW",
    "PRINTBUTTON",
    "PRINTBUTTONC",
    "PRINTBUTTONLC",
    "PRINTPLAIN",
    "PRINTPLAINFORM",
    "PRINT_ABL",
    "PRINT_TALENT",
    "PRINT_MARK",
    "PRINT_EXP",
    "PRINT_PALAM",
    "PRINT_ITEM",
    "PRINT_SHOPITEM",
    "DRAWLINE",
    "BAR",
    "BARL",
    "TIMES",
    "WAIT",
    "INPUT",
    "INPUTS",
    "TINPUT",
    "TINPUTS",
    "TONEINPUT",
    "TONEINPUTS",
    "TWAIT",
    "WAITANYKEY",
    "FORCEWAIT",
    "ONEINPUT",
    "ONEINPUTS",
    "CLEARLINE",
    "REUSELASTLINE",
    "AWAIT",
    "UPCHECK",
    "CUPCHECK",
    "ADDCHARA",
    "ADDSPCHARA",
    "ADDDEFCHARA",
    "ADDVOIDCHARA",
    "DELCHARA",
    "PUTFORM",
    "QUIT",
    "OUTPUTLOG",
    "BEGIN",
    "SAVEGAME",
    "LOADGAME",
    "SAVEDATA",
    "LOADDATA",
    "DELDATA",
    "SAVEGLOBAL",
    "LOADGLOBAL",
    "RESETDATA",
    "RESETGLOBAL",
    "SIF",
    "IF",
    "ELSE",
    "ELSEIF",
    "ENDIF",
    "SELECTCASE",
    "CASE",
    "CASEELSE",
    "ENDSELECT",
    "REPEAT",
    "REND",
    "FOR",
    "NEXT",
    "WHILE",
    "WEND",
    "DO",
    "LOOP",
    "CONTINUE",
    "BREAK",
    "RETURN",
    "RETURNFORM",
    "RETURNF",
    "STRLEN",
    "STRLENFORM",
    "STRLENU",
    "STRLENFORMU",
    "SWAPCHARA",
    "COPYCHARA",
    "ADDCOPYCHARA",
    "SPLIT",
    "SETCOLOR",
    "SETCOLORBYNAME",
    "RESETCOLOR",
    "SETBGCOLOR",
    "SETBGCOLORBYNAME",
    "RESETBGCOLOR",
    "FONTBOLD",
    "FONTITALIC",
    "FONTREGULAR",
    "SORTCHARA",
    "FONTSTYLE",
    "ALIGNMENT",
    "CUSTOMDRAWLINE",
    "DRAWLINEFORM",
    "CLEARTEXTBOX",
    "SETFONT",
    "SWAP",
    "RANDOMIZE",
    "DUMPRAND",
    "INITRAND",
    "REDRAW",
    "CALLTRAIN",
    "STOPCALLTRAIN",
    "DOTRAIN",
    "DATA",
    "DATAFORM",
    "ENDDATA",
    "DATALIST",
    "ENDLIST",
    "STRDATA",
    "SETBIT",
    "CLEARBIT",
    "INVERTBIT",
    "DELALLCHARA",
    "PICKUPCHARA",
    "VARSET",
    "CVARSET",
    "RESET_STAIN",
    "FORCEKANA",
    "SKIPDISP",
    "NOSKIP",
    "ENDNOSKIP",
    "ARRAYSHIFT",
    "ARRAYREMOVE",
    "ARRAYSORT",
    "ARRAYCOPY",
    "JUMP",
    "CALL",
    "TRYJUMP",
    "TRYCALL",
    "JUMPFORM",
    "CALLFORM",
    "TRYJUMPFORM",
    "TRYCALLFORM",
    "TRYCJUMP",
    "TRYCCALL",
    "TRYCJUMPFORM",
    "TRYCCALLFORM",
    "CALLEVENT",
    "CALLF",
    "CALLFORMF",
    "RESTART",
    "QUIT_AND_RESTART",
    "FORCE_QUIT",
    "FORCE_QUIT_AND_RESTART",
    "FORCE_BEGIN",
    "TRYCALLF",
    "TRYCALLFORMF",
    "VARI",
    "VARS",
    "UPDATECHECK",
    "CALLSHARP",
    "PLAYSOUND",
    "STOPSOUND",
    "PLAYBGM",
    "STOPBGM",
    "SETSOUNDVOLUME",
    "SETBGMVOLUME",
    "BITMAP_CACHE_ENABLE",
    "GOTO",
    "TRYGOTO",
    "GOTOFORM",
    "TRYGOTOFORM",
    "TRYCGOTO",
    "TRYCGOTOFORM",
    "CATCH",
    "ENDCATCH",
    "TRYCALLLIST",
    "TRYJUMPLIST",
    "TRYGOTOLIST",
    "FUNC",
    "ENDFUNC",
    "DEBUGPRINT",
    "DEBUGPRINTL",
    "DEBUGPRINTFORM",
    "DEBUGPRINTFORML",
    "DEBUGCLEAR",
    "ASSERT",
    "THROW",
    "SAVEVAR",
    "LOADVAR",
    "SAVECHARA",
    "LOADCHARA",
    "REF",
    "REFBYNAME",
    "HTML_PRINT",
    "HTML_TAGSPLIT",
    "PRINT_IMG",
    "PRINT_RECT",
    "PRINT_SPACE",
    "TOOLTIP_SETCOLOR",
    "TOOLTIP_SETDELAY",
    "TOOLTIP_SETDURATION",
    "INPUTMOUSEKEY",
    "VARSIZE",
    "GETTIME",
    "POWER",
    "PRINTCPERLINE",
    "SAVENOS",
    "ENCODETOUNI",
    "ARRAYSORTLOCALE",
    "MATCHALL",
    "DT_COLUMN_OPTIONS",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DefinedNameType {
    Reserved,
    SystemVariable,
    SystemMethod,
    SystemInstruction,
    UserGlobalVariable,
    UserMacro,
    UserMethod,
    UserRefMethod,
}

/// Variable descriptor returned when resolving an identifier.
#[derive(Debug, Clone)]
pub enum ResolvedVariable {
    Builtin(VariableCode),
    Local(VariableCode),
    UserGlobal(UserDefinedVarDef),
    UserChara { slot: usize, def: UserDefinedVarDef },
    UserPrivate(UserDefinedVarDef),
}

/// How the global declarations of two dictionaries differ (differential hot reload).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclarationDiff {
    Same,
    /// Only `CHARADATA` variables differ.
    CharaDataOnly,
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserMethodParam {
    pub value_type: ValueType,
    pub is_ref: bool,
    pub ref_dims: u8,
    pub ref_is_chara: bool,
    pub default_val: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserMethodSignature {
    pub ret_type: ValueType,
    pub params: Vec<UserMethodParam>,
    pub unchecked_args: bool,
}

/// Non-global identifier, macro, and user-defined variable dictionary (`IdentifierDictionary.cs`).
#[derive(Debug, Clone)]
pub struct IdentifierDictionary {
    ic_variable: bool,
    ic_function: bool,
    name_dic: FxHashMap<String, DefinedNameType>,
    builtin_methods: FxHashMap<String, BuiltinMethodId>,
    llm_enabled: bool,
    /// Emuera.NET's VARI / VARS statements are on (setting.json UseScopedVariableInstruction).
    scoped_var_instructions: bool,
    /// Config `AllowFunctionOverloading` / `WarnFunctionOverloading` (label-name collision checks).
    allow_function_overloading: bool,
    warn_function_overloading: bool,
    llm_exposed_vars: Vec<(String, String)>,
    macros: FxHashMap<String, DefineMacro>,
    user_global_vars: indexmap::IndexMap<String, UserDefinedVarDef, rustc_hash::FxBuildHasher>,
    user_chara_vars: FxHashMap<String, (usize, UserDefinedVarDef)>,
    user_methods: FxHashMap<String, UserMethodSignature>,
    local_slots: indexmap::IndexSet<String, rustc_hash::FxBuildHasher>,
    private_dim_names: FxHashSet<String>,
    disabled_names: FxHashSet<String>,
    forbidden_vars: FxHashSet<VariableCode>,
}

impl IdentifierDictionary {
    pub fn new(config: &Config, constant: &ConstantData) -> Self {
        let ic_variable = config.ignore_case;
        let ic_function = config.ignore_case && !config.compati_function_noignore_case;

        let mut name_dic = FxHashMap::default();
        for &w in RESERVED_WORDS {
            name_dic.insert(w.to_string(), DefinedNameType::Reserved);
        }

        let mut builtin_methods = FxHashMap::with_capacity_and_hasher(BUILTIN_METHODS.len(), FxBuildHasher);
        for meta in BUILTIN_METHODS.iter().filter(|meta| !meta.id.is_llm_opt_in()) {
            let key = normalize_key(meta.name, ic_function);
            builtin_methods.insert(key.clone(), meta.id);
            name_dic.insert(meta.name.to_string(), DefinedNameType::SystemMethod);
        }

        for code in VariableCode::all_defined() {
            let name = code.canonical_name();
            name_dic
                .entry(name.to_string())
                .or_insert(DefinedNameType::SystemVariable);
        }

        for &inst in BUILTIN_INSTRUCTIONS {
            // Emuera.NET registers VARI / VARS only with UseScopedVariableInstruction.
            if matches!(inst, "VARI" | "VARS") && !config.use_scoped_variable_instruction {
                continue;
            }
            name_dic
                .entry(inst.to_string())
                .or_insert(DefinedNameType::SystemInstruction);
        }

        let mut forbidden_vars = FxHashSet::default();
        for code in VariableCode::all_defined() {
            if is_var_zero_length(code, constant) {
                forbidden_vars.insert(code);
            }
        }

        Self {
            ic_variable,
            ic_function,
            name_dic,
            builtin_methods,
            llm_enabled: false,
            scoped_var_instructions: config.use_scoped_variable_instruction,
            allow_function_overloading: config.allow_function_overloading,
            warn_function_overloading: config.warn_function_overloading,
            llm_exposed_vars: Vec::new(),
            macros: FxHashMap::default(),
            user_global_vars: Default::default(),
            user_chara_vars: FxHashMap::default(),
            user_methods: FxHashMap::default(),
            local_slots: Default::default(),
            private_dim_names: FxHashSet::default(),
            disabled_names: FxHashSet::default(),
            forbidden_vars,
        }
    }

    pub fn enable_llm(&mut self) {
        if self.llm_enabled {
            return;
        }
        self.llm_enabled = true;
        for meta in BUILTIN_METHODS.iter().filter(|meta| meta.id.is_llm_opt_in()) {
            self.builtin_methods
                .insert(self.norm_func(meta.name), meta.id);
            self.name_dic
                .insert(meta.name.to_owned(), DefinedNameType::SystemMethod);
        }
        for code in FunctionCode::LLM_OPT_IN_CODES {
            self.name_dic.insert(
                code.canonical_name().to_owned(),
                DefinedNameType::SystemInstruction,
            );
        }
    }

    pub fn llm_enabled(&self) -> bool {
        self.llm_enabled
    }

    pub fn scoped_var_instructions(&self) -> bool {
        self.scoped_var_instructions
    }

    pub fn add_llm_exposed_var(&mut self, table: impl Into<String>, name: impl Into<String>) {
        self.llm_exposed_vars.push((table.into(), name.into()));
    }

    pub fn llm_exposed_vars(&self) -> &[(String, String)] {
        &self.llm_exposed_vars
    }

    pub(crate) fn llm_opt_in_name_conflict(&self) -> Option<&'static str> {
        BUILTIN_METHODS
            .iter()
            .filter(|meta| meta.id.is_llm_opt_in())
            .map(|meta| meta.name)
            .chain(FunctionCode::LLM_OPT_IN_CODES.map(FunctionCode::canonical_name))
            .find(|&name| {
                matches!(
                    self.get_defined_name_type(name),
                    Some(DefinedNameType::UserMacro | DefinedNameType::UserGlobalVariable)
                )
            })
    }

    pub fn ic_variable(&self) -> bool {
        self.ic_variable
    }

    pub fn ic_function(&self) -> bool {
        self.ic_function
    }

    pub fn norm_var(&self, name: &str) -> String {
        normalize_key(name, self.ic_variable)
    }

    pub fn norm_func(&self, name: &str) -> String {
        normalize_key(name, self.ic_function)
    }

    pub fn use_macro(&self) -> bool {
        !self.macros.is_empty()
    }

    /// Compares everything a script declares globally: user global and `CHARADATA` variables
    /// (type, dimensions, flags, defaults), `#DEFINE` macros, `#FUNCTION(S)` signatures and the
    /// LLM header directives. Per-function private declarations live on the program's labels.
    pub fn declaration_diff(&self, other: &Self) -> DeclarationDiff {
        if self.user_global_vars != other.user_global_vars
            || self.macros != other.macros
            || self.user_methods != other.user_methods
            || self.llm_enabled != other.llm_enabled
            || self.llm_exposed_vars != other.llm_exposed_vars
        {
            DeclarationDiff::Changed
        } else if self.user_chara_vars != other.user_chara_vars {
            DeclarationDiff::CharaDataOnly
        } else {
            DeclarationDiff::Same
        }
    }

    /// Names of user-defined global and character variables (`#DIM` / `#DIMS` in ERH), sorted.
    pub fn user_var_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .user_global_vars
            .values()
            .map(|d| d.name.clone())
            .chain(self.user_chara_vars.values().map(|(_, d)| d.name.clone()))
            .collect();
        names.sort();
        names
    }

    /// `#DEFINE` macro names, sorted.
    pub fn macro_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.macros.values().map(|m| m.keyword.clone()).collect();
        names.sort();
        names
    }

    pub fn has_macro(&self, name: &str) -> bool {
        self.get_macro(name).is_some()
    }

    pub fn macro_count(&self) -> usize {
        self.macros.len()
    }

    pub(crate) fn link_local_slots(&mut self, program: &mut crate::Program) {
        self.local_slots.clear();
        for label in &mut program.labels {
            let (index, _) = self.local_slots.insert_full(label.key.to_string());
            label.local_slot = u32::try_from(index).expect("local slot overflow");
        }
    }

    pub fn local_slot(&self, key: &str) -> u32 {
        self.local_slots.get_index_of(key).and_then(|n| u32::try_from(n).ok()).unwrap_or(u32::MAX)
    }

    pub fn user_global_slot(&self, name: &str) -> u32 {
        self.user_global_vars.get_index_of(name).and_then(|n| u32::try_from(n).ok()).unwrap_or(u32::MAX)
    }

    pub fn user_global_var_count(&self) -> usize {
        self.user_global_vars.len()
    }

    pub fn user_chara_var_count(&self) -> usize {
        self.user_chara_vars.len()
    }

    pub fn is_forbidden_var(&self, code: VariableCode) -> bool {
        self.forbidden_vars.contains(&code)
    }

    pub fn get_builtin_method(&self, name: &str) -> Option<BuiltinMethodId> {
        let key = self.norm_func(name);
        self.builtin_methods.get(&key).copied()
    }

    pub fn get_user_method_type(&self, name: &str) -> Option<ValueType> {
        let key = self.norm_func(name);
        self.user_methods.get(&key).map(|sig| sig.ret_type)
    }

    pub fn get_user_method_sig(&self, name: &str) -> Option<&UserMethodSignature> {
        let key = self.norm_func(name);
        self.user_methods.get(&key)
    }

    pub fn register_user_method(&mut self, name: &str, ret_type: ValueType) {
        let key = self.norm_func(name);
        self.user_methods.insert(
            key,
            UserMethodSignature {
                ret_type,
                params: Vec::new(),
                unchecked_args: true,
            },
        );
    }

    pub fn register_user_method_sig(&mut self, name: &str, sig: UserMethodSignature) {
        let key = self.norm_func(name);
        self.user_methods.insert(key, sig);
    }

    pub fn is_event_label_name(&self, name: &str) -> bool {
        matches!(
            name.to_ascii_uppercase().as_str(),
            "EVENTFIRST"
                | "EVENTTRAIN"
                | "EVENTSHOP"
                | "EVENTBUY"
                | "EVENTCOM"
                | "EVENTTURNEND"
                | "EVENTCOMEND"
                | "EVENTEND"
                | "EVENTLOAD"
        )
    }

    pub fn is_system_label_name(&self, name: &str) -> bool {
        let upper = name.to_ascii_uppercase();
        if self.is_event_label_name(&upper) {
            return true;
        }
        if matches!(
            upper.as_str(),
            "SHOW_SHOP"
                | "BUY"
                | "SHOW_STATUS"
                | "SHOW_USERCOM"
                | "USERCOM"
                | "SOURCE_CHECK"
                | "SHOW_JUEL"
                | "SHOW_ABLUP_SELECT"
                | "USERABLUP"
                | "TURNEND"
                | "USERSHOP"
                | "CALLTRAINEND"
                | "SYSTEM_TITLE"
                | "SYSTEM_AUTOSAVE"
                | "SYSTEM_LOADEND"
                | "TITLE_LOADGAME"
        ) {
            return true;
        }
        if let Some(rest) = upper.strip_prefix("COM")
            && !rest.is_empty()
            && rest.chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
        if let Some(rest) = upper.strip_prefix("ABLUP")
            && !rest.is_empty()
            && rest.chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
        false
    }

    /// Validates an ERB `@` or `$` label name (`IdentifierDictionary.CheckUserLabelName`).
    /// Returns `(warning_or_error_message, is_fatal_error)`.
    pub fn check_user_label_name(&self, name: &str, is_dollar: bool) -> (Option<String>, bool) {
        let kind = if is_dollar { "ジャンプ先ラベル" } else { "関数" };
        if name.is_empty() {
            return (Some(format!("{kind}名が指定されていません")), true);
        }
        if has_bad_identifier_char(name) {
            return (
                Some(format!("{kind}名{name}に\"_\"以外の記号が含まれています")),
                true,
            );
        }
        // C# IdentifierDictionary.cs:207: `if (!isFunction || ...) return;` — `$` jump
        // labels live in their own namespace, so collisions with instruction/variable
        // names (e.g. `$LOOP`) are never reported.
        if is_dollar {
            return (None, false);
        }
        // C# L207: `if (!isFunction || !Config.WarnFunctionOverloading) return;`, then the
        // L212-252 switch. User globals and plain user functions are not reported at all.
        if !self.warn_function_overloading {
            return (None, false);
        }
        let allow = self.allow_function_overloading;
        let lookup = self.norm_func(name);
        if let Some(ty) = self.name_dic.get(&lookup) {
            let (msg, fatal) = match ty {
                DefinedNameType::Reserved if allow => (
                    format!("関数名{name}はEmueraの予約語と衝突しています。Emuera専用構文の構文解析に支障をきたす恐れがあります"),
                    false,
                ),
                DefinedNameType::Reserved => (format!("関数名{name}はEmueraの予約語です"), true),
                DefinedNameType::SystemMethod if allow => {
                    (format!("関数名{name}はEmueraの式中関数を上書きします"), false)
                }
                DefinedNameType::SystemMethod => {
                    (format!("関数名{name}はEmueraの式中関数名として使われています"), true)
                }
                DefinedNameType::SystemVariable => {
                    (format!("関数名{name}はEmueraの変数で使われています"), false)
                }
                DefinedNameType::SystemInstruction => {
                    (format!("関数名{name}はEmueraの変数もしくは命令で使われています"), false)
                }
                DefinedNameType::UserMacro => (format!("関数名{name}はマクロに使用されています"), true),
                DefinedNameType::UserRefMethod => {
                    (format!("関数名{name}は参照型関数の名称に使用されています"), true)
                }
                DefinedNameType::UserGlobalVariable | DefinedNameType::UserMethod => {
                    return (None, false);
                }
            };
            return (Some(msg), fatal);
        }
        (None, false)
    }

    pub fn get_defined_name_type(&self, name: &str) -> Option<DefinedNameType> {
        let key = if self.ic_variable == self.ic_function {
            self.norm_var(name)
        } else {
            // Try variable normalization first, then function normalization.
            if let Some(&ty) = self.name_dic.get(&self.norm_var(name)) {
                return Some(ty);
            }
            self.norm_func(name)
        };
        self.name_dic.get(&key).copied().or_else(|| {
            self.get_user_method_sig(name).map(|_| DefinedNameType::UserMethod)
        })
    }

    pub fn check_user_var_name(&self, name: &str) -> Result<(), EmueraError> {
        if has_bad_identifier_char(name) {
            return Err(EmueraError::code(format!(
                "変数名{name}に\"_\"以外の記号が含まれています"
            )));
        }
        let lookup = self.norm_var(name);
        if let Some(ty) = self.name_dic.get(&lookup) {
            return Err(EmueraError::code(match ty {
                DefinedNameType::Reserved => format!("変数名{name}はEmueraの予約語です"),
                DefinedNameType::SystemInstruction | DefinedNameType::SystemMethod => {
                    format!("変数名{name}はEmueraの命令名として使われています")
                }
                DefinedNameType::SystemVariable => {
                    format!("変数名{name}はEmueraの変数名として使われています")
                }
                DefinedNameType::UserMacro => {
                    format!("変数名{name}は既にマクロ名に使用されています")
                }
                DefinedNameType::UserGlobalVariable => {
                    format!("変数名{name}はユーザー定義の広域変数名に使用されています")
                }
                DefinedNameType::UserMethod | DefinedNameType::UserRefMethod => {
                    format!("変数名{name}は参照型関数の名称に使用されています")
                }
            }));
        }
        Ok(())
    }

    pub fn check_user_private_var_name(&mut self, name: &str) -> Result<(), EmueraError> {
        self.register_private_name(name, false)
    }

    /// VARI/VARS are function-scoped even when the corresponding built-in is disabled.
    pub(crate) fn register_scoped_name(&mut self, name: &str) -> Result<(), EmueraError> {
        self.register_private_name(name, self.scoped_var_instructions)
    }

    fn register_private_name(&mut self, name: &str, scoped: bool) -> Result<(), EmueraError> {
        if name.is_empty() {
            return Err(EmueraError::code("変数名がありません"));
        }
        if has_bad_identifier_char(name) {
            return Err(EmueraError::code(format!(
                "変数名{name}に\"_\"以外の記号が含まれています"
            )));
        }
        if name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return Err(EmueraError::code(format!(
                "変数名{name}が半角数字から始まっています"
            )));
        }
        let lookup = self.norm_var(name);
        if let Some(ty) = self.name_dic.get(&lookup) {
            // Type keywords can be local names in this declaration context (e.g. VARI STR).
            // Keep macro, instruction and other reserved names protected.
            if scoped && (matches!(ty, DefinedNameType::SystemVariable | DefinedNameType::UserGlobalVariable)
                || matches!(ty, DefinedNameType::Reserved) && matches!(lookup.as_str(), "INT" | "STR"))
            {
                self.private_dim_names.insert(lookup);
                return Ok(());
            }
            return Err(EmueraError::code(match ty {
                DefinedNameType::Reserved => format!("変数名{name}はEmueraの予約語です"),
                DefinedNameType::SystemInstruction | DefinedNameType::SystemMethod => {
                    format!("変数名{name}はEmueraの命令名として使われています")
                }
                DefinedNameType::SystemVariable => {
                    format!("変数名{name}はEmueraの変数名として使われています")
                }
                DefinedNameType::UserMacro => {
                    format!("変数名{name}はマクロに使用されています")
                }
                DefinedNameType::UserGlobalVariable => {
                    format!("変数名{name}はユーザー定義の広域変数名に使用されています")
                }
                DefinedNameType::UserMethod | DefinedNameType::UserRefMethod => {
                    format!("変数名{name}は参照型関数の名称に使用されています")
                }
            }));
        }
        self.private_dim_names.insert(lookup);
        Ok(())
    }

    pub fn check_user_macro_name(&self, name: &str) -> Result<(), EmueraError> {
        if has_bad_identifier_char(name) {
            return Err(EmueraError::code(format!(
                "マクロ名{name}に\"_\"以外の記号が含まれています"
            )));
        }
        let lookup = self.norm_var(name);
        if let Some(ty) = self.name_dic.get(&lookup) {
            return Err(EmueraError::code(match ty {
                DefinedNameType::Reserved => format!("マクロ名{name}はEmueraの予約語です"),
                DefinedNameType::SystemInstruction | DefinedNameType::SystemMethod => {
                    format!("マクロ名{name}はEmueraの命令名として使われています")
                }
                DefinedNameType::SystemVariable => {
                    format!("マクロ名{name}はEmueraの変数名として使われています")
                }
                DefinedNameType::UserMacro => {
                    format!("マクロ名{name}は既にマクロ名に使用されています")
                }
                DefinedNameType::UserGlobalVariable => {
                    format!("マクロ名{name}はユーザー定義の広域変数名に使用されています")
                }
                DefinedNameType::UserMethod | DefinedNameType::UserRefMethod => {
                    format!("マクロ名{name}は参照型関数の名称に使用されています")
                }
            }));
        }
        Ok(())
    }

    pub fn add_macro(&mut self, mut def: DefineMacro) -> Result<(), EmueraError> {
        self.check_user_macro_name(&def.keyword)?;
        let key = self.norm_var(&def.keyword);
        def.keyword = key.clone();
        self.name_dic.insert(key.clone(), DefinedNameType::UserMacro);
        self.macros.insert(key, def);
        Ok(())
    }

    pub fn add_user_var(
        &mut self,
        mut def: UserDefinedVarDef,
        vars: &mut VariableData,
    ) -> Result<(), EmueraError> {
        self.check_user_var_name(&def.name)?;
        let key = self.norm_var(&def.name);
        def.name = key.clone();
        self.name_dic
            .insert(key.clone(), DefinedNameType::UserGlobalVariable);

        if def.chara_data {
            let slot = vars.user_def_chara_defs.len();
            vars.user_def_chara_defs.push(def.clone());
            for ch in &mut vars.characters {
                ch.user_def_vars
                    .push(emuera_data::UserDefCharaArray::from_def(&def));
            }
            self.user_chara_vars.insert(key, (slot, def));
        } else {
            vars.user_def_storage.insert_definition(&def);
            vars.user_def_defs.push(def.clone());
            self.user_global_vars.insert(key, def);
        }
        Ok(())
    }

    pub fn resolve_variable(
        &self,
        name: &str,
        sub_key: Option<&str>,
        allow_private: Option<&crate::program::PrivateVarDefs>,
    ) -> Result<Option<ResolvedVariable>, EmueraError> {
        let key = self.norm_var(name);
        if let Some(priv_map) = allow_private
            && let Some(def) = priv_map.get(&key)
        {
            if sub_key.is_some() {
                return Err(EmueraError::code(format!(
                    "プライベート変数{key}に対して@が使われました"
                )));
            }
            return Ok(Some(ResolvedVariable::UserPrivate(def.clone())));
        }

        if let Some(code) = VariableCode::from_name(&key, self.ic_variable) {
            if code.is_local() {
                if self.is_forbidden_var(code) {
                    return Err(EmueraError::code(format!(
                        "呼び出された変数\"{key}\"は設定により使用が禁止されています"
                    )));
                }
                return Ok(Some(ResolvedVariable::Local(code)));
            }
            if self.is_forbidden_var(code) {
                return Err(EmueraError::code(format!(
                    "呼び出された変数\"{}\"は設定により使用が禁止されています",
                    code.canonical_name()
                )));
            }
            if sub_key.is_some() {
                return Err(EmueraError::code(format!(
                    "ローカル変数でない変数{key}に対して@が使われました"
                )));
            }
            return Ok(Some(ResolvedVariable::Builtin(code)));
        }

        if let Some((slot, def)) = self.user_chara_vars.get(&key) {
            if sub_key.is_some() {
                return Err(EmueraError::code(format!(
                    "ローカル変数でない変数{key}に対して@が使われました"
                )));
            }
            return Ok(Some(ResolvedVariable::UserChara {
                slot: *slot,
                def: def.clone(),
            }));
        }

        if let Some(def) = self.user_global_vars.get(&key) {
            if sub_key.is_some() {
                return Err(EmueraError::code(format!(
                    "ローカル変数でない変数{key}に対して@が使われました"
                )));
            }
            return Ok(Some(ResolvedVariable::UserGlobal(def.clone())));
        }

        if sub_key.is_some() {
            return Err(EmueraError::code("@の使い方が不正です"));
        }
        Ok(None)
    }

    pub fn throw_unknown_identifier(
        &self,
        raw: &str,
        is_func: bool,
        pos: Option<&ScriptPosition>,
    ) -> EmueraError {
        let lookup = self.norm_var(raw);
        if self.disabled_names.contains(&lookup) {
            return EmueraError::Code {
                message: format!("\"{raw}\"は#DISABLEが宣言されています"),
                position: pos.cloned(),
            };
        }
        if !is_func && self.private_dim_names.contains(&lookup) {
            return EmueraError::IdentifierNotFound {
                name: raw.to_string(),
                message: format!("変数\"{raw}\"はこの関数中では定義されていません"),
                position: pos.cloned(),
            };
        }
        if let Some(ty) = self.name_dic.get(&lookup) {
            let msg = match ty {
                DefinedNameType::Reserved => {
                    Some(format!("Emueraの予約語\"{raw}\"が不正な使われ方をしています"))
                }
                DefinedNameType::SystemVariable | DefinedNameType::UserGlobalVariable => {
                    if is_func {
                        Some(format!("変数名\"{raw}\"が関数のように使われています"))
                    } else {
                        None
                    }
                }
                DefinedNameType::SystemMethod | DefinedNameType::UserMethod | DefinedNameType::UserRefMethod => {
                    if !is_func {
                        Some(format!("関数名\"{raw}\"が変数のように使われています"))
                    } else {
                        None
                    }
                }
                DefinedNameType::UserMacro => Some(format!("予期しないマクロ名\"{raw}\"です")),
                DefinedNameType::SystemInstruction => Some(if is_func {
                    format!("命令名\"{raw}\"が関数のように使われています")
                } else {
                    format!("命令名\"{raw}\"が変数のように使われています")
                }),
            };
            if let Some(message) = msg {
                return EmueraError::Code {
                    message,
                    position: pos.cloned(),
                };
            }
        }
        EmueraError::IdentifierNotFound {
            name: lookup.clone(),
            message: format!("\"{lookup}\"は解釈できない識別子です"),
            position: pos.cloned(),
        }
    }
}

impl MacroProvider for IdentifierDictionary {
    fn get_macro(&self, name: &str) -> Option<&DefineMacro> {
        let key = self.norm_var(name);
        self.macros.get(&key)
    }
}

pub fn normalize_key(name: &str, ignore_case: bool) -> String {
    if ignore_case {
        name.to_ascii_uppercase()
    } else {
        name.to_string()
    }
}

pub fn has_bad_identifier_char(name: &str) -> bool {
    name.chars().any(|c| BAD_SYMBOL_AS_IDENTIFIER.contains(&c))
}

fn is_var_zero_length(code: VariableCode, constant: &ConstantData) -> bool {
    if code.is_calc() {
        return false;
    }
    if code.is_chara() {
        if code.is_array_2d() {
            let (d0, d1) = if code.is_int() {
                constant.character_int_array_2d_length[code.slot_index()]
            } else {
                constant.character_str_array_2d_length[code.slot_index()]
            };
            return d0 == 0 || d1 == 0;
        }
        if code.is_array_1d() {
            let len = if code.is_int() {
                constant.character_int_array_length[code.slot_index()]
            } else {
                constant.character_str_array_length[code.slot_index()]
            };
            return len == 0;
        }
        return false;
    }
    if code.is_array_3d() {
        let (d0, d1, d2) = if code.is_int() {
            constant.variable_int_array_3d_length[code.slot_index()]
        } else {
            constant.variable_str_array_3d_length[code.slot_index()]
        };
        return d0 == 0 || d1 == 0 || d2 == 0;
    }
    if code.is_array_2d() {
        let (d0, d1) = if code.is_int() {
            constant.variable_int_array_2d_length[code.slot_index()]
        } else {
            constant.variable_str_array_2d_length[code.slot_index()]
        };
        return d0 == 0 || d1 == 0;
    }
    if code.is_array_1d() {
        if let Some(table) = emuera_data::CsvNameTable::from_var_code(code) {
            return constant.csv_name_list(table).is_empty();
        }
        let len = if code.is_int() {
            constant.variable_int_array_length[code.slot_index()]
        } else {
            constant.variable_str_array_length[code.slot_index()]
        };
        return len == 0;
    }
    false
}
