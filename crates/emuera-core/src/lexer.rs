use crate::error::{DiagnosticSink, EmueraError, ScriptPosition, WarningLevel};
use crate::stream::StringStream;
use serde::{Deserialize, Serialize};

const MAX_EXPAND_MACRO: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LexEndWith {
    None,
    EoL,
    Operator,
    Question,
    Percent,
    RightCurlyBrace,
    Comma,
    GreaterThan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FormStrEndWith {
    None,
    EoL,
    DoubleQuotation,
    Sharp,
    YenAt,
    Comma,
    LeftParenthesisBracketCommaSemicolon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StrEndWith {
    None,
    EoL,
    SingleQuotation,
    DoubleQuotation,
    Comma,
    LeftParenthesisBracketCommaSemicolon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LexAnalyzeFlag(u8);

impl LexAnalyzeFlag {
    pub const NONE: Self = Self(0);
    pub const ANALYZE_PRINT_V: Self = Self(1);
    pub const ALLOW_ASSIGNMENT: Self = Self(2);
    pub const ALLOW_SINGLE_QUOTATION_STR: Self = Self(4);

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OperatorCode {
    Null,
    Plus,
    Minus,
    Mult,
    Div,
    Mod,
    Equal,
    Greater,
    Less,
    GreaterEqual,
    LessEqual,
    NotEqual,
    Increment,
    Decrement,
    And,
    Or,
    Xor,
    Nand,
    Nor,
    BitAnd,
    BitOr,
    BitXor,
    Not,
    BitNot,
    RightShift,
    LeftShift,
    TernaryA,
    TernaryB,
    Assignment,
    AssignmentStr,
}

impl OperatorCode {
    pub fn is_unary(self) -> bool {
        matches!(
            self,
            Self::Plus | Self::Minus | Self::Increment | Self::Decrement | Self::Not | Self::BitNot
        )
    }

    pub fn is_unary_after(self) -> bool {
        matches!(self, Self::Increment | Self::Decrement)
    }

    pub fn is_binary(self) -> bool {
        matches!(
            self,
            Self::Plus
                | Self::Minus
                | Self::Mult
                | Self::Div
                | Self::Mod
                | Self::Equal
                | Self::Greater
                | Self::Less
                | Self::GreaterEqual
                | Self::LessEqual
                | Self::NotEqual
                | Self::And
                | Self::Or
                | Self::Xor
                | Self::Nand
                | Self::Nor
                | Self::BitAnd
                | Self::BitOr
                | Self::BitXor
                | Self::RightShift
                | Self::LeftShift
        )
    }

    pub fn is_ternary(self) -> bool {
        matches!(self, Self::TernaryA | Self::TernaryB)
    }

    pub fn priority(self) -> i32 {
        match self {
            Self::Mult | Self::Div | Self::Mod => 0x90,
            Self::Plus | Self::Minus => 0x80,
            Self::RightShift | Self::LeftShift => 0x70,
            Self::Greater | Self::Less | Self::GreaterEqual | Self::LessEqual => 0x65,
            Self::Equal | Self::NotEqual => 0x60,
            Self::BitAnd | Self::BitOr | Self::BitXor => 0x50,
            Self::And | Self::Or | Self::Xor | Self::Nand | Self::Nor => 0x40,
            Self::TernaryB => 0x10,
            Self::TernaryA => 0x05,
            Self::Assignment | Self::AssignmentStr => 0xFE,
            Self::Null | Self::Increment | Self::Decrement | Self::Not | Self::BitNot => 0x00,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Null => "",
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Mult => "*",
            Self::Div => "/",
            Self::Mod => "%",
            Self::Equal => "==",
            Self::Greater => ">",
            Self::Less => "<",
            Self::GreaterEqual => ">=",
            Self::LessEqual => "<=",
            Self::NotEqual => "!=",
            Self::Increment => "++",
            Self::Decrement => "--",
            Self::And => "&&",
            Self::Or => "||",
            Self::Xor => "^^",
            Self::Nand => "!&",
            Self::Nor => "!|",
            Self::BitAnd => "&",
            Self::BitOr => "|",
            Self::BitXor => "^",
            Self::Not => "!",
            Self::BitNot => "~",
            Self::RightShift => ">>",
            Self::LeftShift => "<<",
            Self::TernaryA => "?",
            Self::TernaryB => "#",
            Self::Assignment => "=",
            Self::AssignmentStr => "'=",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrFormWord {
    pub strs: Vec<String>,
    pub sub_words: Vec<SubWord>,
}

impl StrFormWord {
    pub fn set_is_macro(&mut self) {
        for sub in &mut self.sub_words {
            sub.set_is_macro();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubWord {
    TripleSymbol {
        code: char,
        is_macro: bool,
    },
    CurlyBrace {
        words: WordCollection,
        is_macro: bool,
    },
    Percent {
        words: WordCollection,
        is_macro: bool,
    },
    YenAt {
        cond: WordCollection,
        left: StrFormWord,
        right: Option<StrFormWord>,
        is_macro: bool,
    },
}

impl SubWord {
    pub fn set_is_macro(&mut self) {
        match self {
            Self::TripleSymbol { is_macro, .. } => *is_macro = true,
            Self::CurlyBrace { words, is_macro } | Self::Percent { words, is_macro } => {
                *is_macro = true;
                words.set_is_macro();
            }
            Self::YenAt {
                cond,
                left,
                right,
                is_macro,
            } => {
                *is_macro = true;
                cond.set_is_macro();
                left.set_is_macro();
                if let Some(r) = right {
                    r.set_is_macro();
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Word {
    Null,
    Identifier(String),
    LiteralInt(i64),
    LiteralStr(String),
    Operator(OperatorCode),
    Symbol(char),
    StrForm(StrFormWord),
    MacroArg(usize),
}

impl Word {
    pub fn word_type(&self) -> char {
        match self {
            Self::Null => '\0',
            Self::Identifier(_) => 'A',
            Self::LiteralInt(_) => '0',
            Self::LiteralStr(_) => '"',
            Self::Operator(_) => '=',
            Self::Symbol(c) => *c,
            Self::StrForm(_) => 'F',
            Self::MacroArg(_) => 'M',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordEntry {
    pub word: Word,
    pub is_macro: bool,
}

impl WordEntry {
    pub fn new(word: Word) -> Self {
        Self {
            word,
            is_macro: false,
        }
    }

    pub fn set_is_macro(&mut self) {
        self.is_macro = true;
        if let Word::StrForm(sf) = &mut self.word {
            sf.set_is_macro();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WordCollection {
    pub collection: Vec<WordEntry>,
    pub pointer: usize,
}

impl WordCollection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, word: Word) {
        self.collection.push(WordEntry::new(word));
    }

    pub fn add_entry(&mut self, entry: WordEntry) {
        self.collection.push(entry);
    }

    pub fn add_collection(&mut self, other: &WordCollection) {
        self.collection.extend(other.collection.iter().cloned());
    }

    pub fn clear(&mut self) {
        self.collection.clear();
        self.pointer = 0;
    }

    pub fn shift_next(&mut self) {
        self.pointer += 1;
    }

    pub fn current(&self) -> Option<&WordEntry> {
        self.collection.get(self.pointer)
    }

    pub fn current_word(&self) -> &Word {
        self.collection
            .get(self.pointer)
            .map(|e| &e.word)
            .unwrap_or(&Word::Null)
    }

    pub fn eol(&self) -> bool {
        self.pointer >= self.collection.len()
    }

    pub fn insert(&mut self, entry: WordEntry) {
        self.collection.insert(self.pointer, entry);
    }

    pub fn insert_range(&mut self, other: &WordCollection) {
        self.collection
            .splice(self.pointer..self.pointer, other.collection.iter().cloned());
    }

    pub fn remove(&mut self) {
        if self.pointer < self.collection.len() {
            self.collection.remove(self.pointer);
        }
    }

    pub fn set_is_macro(&mut self) {
        for entry in &mut self.collection {
            entry.set_is_macro();
        }
    }

    pub fn clone_slice(&self, start: usize, count: usize) -> Self {
        if start >= self.collection.len() {
            return Self::new();
        }
        let end = start.saturating_add(count).min(self.collection.len());
        Self {
            collection: self.collection[start..end].to_vec(),
            pointer: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DefineMacro {
    pub keyword: String,
    pub statement: WordCollection,
    pub arg_count: usize,
}

impl DefineMacro {
    pub fn new(keyword: impl Into<String>, mut statement: WordCollection, arg_count: usize) -> Self {
        statement.pointer = 0;
        Self {
            keyword: keyword.into(),
            statement,
            arg_count,
        }
    }

    pub fn has_arguments(&self) -> bool {
        self.arg_count != 0
    }

    pub fn single_identifier(&self) -> Option<&str> {
        if self.statement.collection.len() == 1
            && let Word::Identifier(id) = &self.statement.collection[0].word
        {
            return Some(id.as_str());
        }
        None
    }

    pub fn is_null(&self) -> bool {
        self.statement.collection.is_empty()
    }
}

/// Trait decoupling `LexicalAnalyzer` from `IdentifierDictionary` (`GlobalStatic` removal).
pub trait MacroProvider {
    fn get_macro(&self, name: &str) -> Option<&DefineMacro>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct NoMacros;

impl MacroProvider for NoMacros {
    fn get_macro(&self, _name: &str) -> Option<&DefineMacro> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LexOptions {
    pub system_allow_full_space: bool,
    pub system_ignore_triple_symbol: bool,
    pub debug_mode: bool,
    pub use_macro: bool,
    pub has_rename_dic: bool,
}

impl Default for LexOptions {
    fn default() -> Self {
        Self {
            system_allow_full_space: true,
            system_ignore_triple_symbol: false,
            debug_mode: false,
            use_macro: false,
            has_rename_dic: false,
        }
    }
}

pub struct LexicalAnalyzer;

impl LexicalAnalyzer {
    pub fn is_white_space(c: char) -> bool {
        matches!(c, ' ' | '\t' | '　')
    }

    pub fn skip_all_space(st: &mut StringStream) -> usize {
        let mut count = 0;
        while matches!(st.current(), ' ' | '\t' | '　') {
            count += 1;
            st.shift_next();
        }
        count
    }

    pub fn skip_half_space(st: &mut StringStream) -> usize {
        let mut count = 0;
        while st.current() == ' ' {
            count += 1;
            st.shift_next();
        }
        count
    }

    pub fn skip_white_space(st: &mut StringStream, opts: &LexOptions) -> usize {
        let mut count = 0;
        loop {
            match st.current() {
                ' ' | '\t' => {
                    count += 1;
                    st.shift_next();
                }
                '　' => {
                    if !opts.system_allow_full_space {
                        return count;
                    }
                    count += 1;
                    st.shift_next();
                }
                ';' => {
                    if (st.current_equal_to(";#;") && opts.debug_mode)
                        || st.current_equal_to(";!;")
                        || st.current_equal_to(";^;")
                    {
                        st.jump(3);
                        continue;
                    }
                    st.seek_end();
                    return count;
                }
                _ => return count,
            }
        }
    }

    pub fn read_int64(st: &mut StringStream, ret_zero: bool) -> Result<i64, EmueraError> {
        let mut exp_base: i32 = 0;
        let mut exponent: i32 = 0;
        let st_start_pos = st.position();
        let mut from_base: u32 = 10;

        if st.current() == '0' {
            let next = st.next();
            if matches!(next, 'x' | 'X') {
                from_base = 16;
                st.shift_next();
                st.shift_next();
            } else if matches!(next, 'b' | 'B') {
                from_base = 2;
                st.shift_next();
                st.shift_next();
            }
        }

        let cur = st.current();
        if ret_zero
            && cur != '+'
            && cur != '-'
            && !cur.is_ascii_digit()
            && (from_base != 16 || !cur.is_ascii_hexdigit())
        {
            return Ok(0);
        }

        let mut significand = Self::read_digits(st, from_base)?;
        if matches!(st.current(), 'p' | 'P') {
            exp_base = 2;
        } else if matches!(st.current(), 'e' | 'E') {
            exp_base = 10;
        }
        if exp_base != 0 {
            st.shift_next();
            exponent = Self::read_digits(st, from_base)? as i32;
        }
        let st_end_pos = st.position();
        if exp_base != 0 && exponent != 0 {
            let d = (significand as f64) * (exp_base as f64).powi(exponent);
            if d.is_nan()
                || d.is_infinite()
                || d > (i64::MAX as f64)
                || d < (i64::MIN as f64)
            {
                let raw = st.substring(st_start_pos, st_end_pos.saturating_sub(st_start_pos));
                return Err(EmueraError::code(format!(
                    "\"{raw}\"は64ビット符号付整数の範囲を超えています"
                )));
            }
            significand = d as i64;
        }
        Ok(significand)
    }

    fn read_digits(st: &mut StringStream, from_base: u32) -> Result<i64, EmueraError> {
        let start = st.position();
        if matches!(st.current(), '-' | '+') {
            st.shift_next();
        }
        match from_base {
            10 => {
                while !st.eos() && st.current().is_ascii_digit() {
                    st.shift_next();
                }
            }
            16 => {
                while !st.eos() && st.current().is_ascii_hexdigit() {
                    st.shift_next();
                }
            }
            2 => {
                while !st.eos() {
                    let c = st.current();
                    if c.is_ascii_digit() {
                        if c != '0' && c != '1' {
                            return Err(EmueraError::code(
                                "二進法表記の中で使用できない文字が使われています",
                            ));
                        }
                        st.shift_next();
                    } else {
                        break;
                    }
                }
            }
            _ => unreachable!(),
        }
        let str_int = st.substring(start, st.position() - start);
        if str_int.is_empty() {
            return Err(EmueraError::code("数値として認識できる文字が必要です"));
        }
        parse_radix_i64(&str_int, from_base)
    }

    /// Private mod v24: `ISNUMERIC` helper that returns `Ok(false)` on non-numeric strings without throwing.
    pub fn numeric_check(st: &mut StringStream) -> Result<bool, EmueraError> {
        let mut exp_base: i32 = 0;
        let mut exponent: i32 = 0;
        let st_start_pos = st.position();
        let mut from_base: u32 = 10;
        if st.current() == '0' {
            let next = st.next();
            if matches!(next, 'x' | 'X') {
                from_base = 16;
                st.shift_next();
                st.shift_next();
            } else if matches!(next, 'b' | 'B') {
                from_base = 2;
                st.shift_next();
                st.shift_next();
            }
        }
        let cur = st.current();
        if cur != '+'
            && cur != '-'
            && !cur.is_ascii_digit()
            && (from_base != 16 || !cur.is_ascii_hexdigit())
        {
            return Ok(false);
        }
        // C# NumericCheck lets readDigits' CodeEE (overflow, bad binary digit) escape.
        let significand = Self::read_digits(st, from_base)?;
        if matches!(st.current(), 'p' | 'P') {
            exp_base = 2;
        } else if matches!(st.current(), 'e' | 'E') {
            exp_base = 10;
        }
        if exp_base != 0 {
            st.shift_next();
            if st.eos() || !st.current().is_ascii_digit() {
                return Ok(false);
            }
            let exp_val = Self::read_digits(st, from_base)?;
            exponent = exp_val as i32;
        }
        let st_end_pos = st.position();
        if exp_base != 0 && exponent != 0 {
            let d = (significand as f64) * (exp_base as f64).powi(exponent);
            if d.is_nan()
                || d.is_infinite()
                || d > (i64::MAX as f64)
                || d < (i64::MIN as f64)
            {
                let raw = st.substring(st_start_pos, st_end_pos.saturating_sub(st_start_pos));
                return Err(EmueraError::code(format!(
                    "\"{raw}\"は64ビット符号付整数の範囲を超えています"
                )));
            }
        }
        Ok(true)
    }

    pub fn read_double(st: &mut StringStream) -> Result<f64, EmueraError> {
        let start = st.position();
        if matches!(st.current(), '-' | '+') {
            st.shift_next();
        }
        while !st.eos() {
            let c = st.current();
            if c.is_ascii_digit() || c == '.' {
                st.shift_next();
            } else {
                break;
            }
        }
        if matches!(st.current(), 'e' | 'E') {
            st.shift_next();
            if st.current() == '-' {
                st.shift_next();
            }
            while !st.eos() {
                let c = st.current();
                if c.is_ascii_digit() || c == '.' {
                    st.shift_next();
                } else {
                    break;
                }
            }
        }
        let sub = st.substring(start, st.position() - start);
        sub.parse::<f64>()
            .map_err(|_| EmueraError::code(format!("\"{sub}\"は実数値に変換できません")))
    }

    pub fn read_first_identifier(
        st: &mut StringStream,
        opts: &LexOptions,
    ) -> Result<String, EmueraError> {
        let s = Self::read_single_identifier(st, opts)?;
        if s.is_empty() {
            return Err(EmueraError::code("不正な文字で行が始まっています"));
        }
        Ok(s)
    }

    pub fn read_single_identifier_word(
        st: &mut StringStream,
        opts: &LexOptions,
        macros: &dyn MacroProvider,
    ) -> Result<Option<String>, EmueraError> {
        let mut s = Self::read_single_identifier(st, opts)?;
        if s.is_empty() {
            return Ok(None);
        }
        if opts.use_macro {
            let mut count = 0;
            while let Some(macro_def) = macros.get_macro(&s) {
                count += 1;
                if count > MAX_EXPAND_MACRO {
                    return Err(EmueraError::code(format!(
                        "マクロの展開数が1文あたりの上限値{MAX_EXPAND_MACRO}を超えました(自己参照・循環参照のおそれ)"
                    )));
                }
                let Some(next_id) = macro_def.single_identifier() else {
                    return Err(EmueraError::code(format!(
                        "マクロ{}はこの文脈では使用できません(1単語に置き換えるマクロのみが使用できます)",
                        macro_def.keyword
                    )));
                };
                s = next_id.to_string();
            }
        }
        Ok(Some(s))
    }

    pub fn read_single_identifier(
        st: &mut StringStream,
        opts: &LexOptions,
    ) -> Result<String, EmueraError> {
        let start = st.position();
        while !st.eos() {
            match st.current() {
                ' ' | '\t' | '+' | '-' | '*' | '/' | '%' | '=' | '!' | '<' | '>' | '|' | '&'
                | '^' | '~' | '?' | '#' | ')' | '}' | ']' | ',' | ':' | '(' | '{' | '[' | '$'
                | '\\' | '\'' | '"' | '@' | '.' | ';' => break,
                '　' => {
                    if !opts.system_allow_full_space {
                        return Err(EmueraError::code(
                            "予期しない全角スペースを発見しました(この警告はシステムオプション「全角スペースをホワイトスペースに含める」により無視できます)",
                        ));
                    }
                    break;
                }
                _ => st.shift_next(),
            }
        }
        Ok(st.substring(start, st.position() - start))
    }

    pub fn read_string(st: &mut StringStream, end_with: StrEndWith) -> Result<String, EmueraError> {
        let mut buf = String::new();
        loop {
            match st.current() {
                '\0' => break,
                '"' if end_with == StrEndWith::DoubleQuotation => break,
                '\'' if end_with == StrEndWith::SingleQuotation => break,
                ',' if matches!(
                    end_with,
                    StrEndWith::Comma | StrEndWith::LeftParenthesisBracketCommaSemicolon
                ) =>
                {
                    break;
                }
                '(' | '[' | ';'
                    if end_with == StrEndWith::LeftParenthesisBracketCommaSemicolon =>
                {
                    break;
                }
                '\\' => {
                    st.shift_next();
                    match st.current() {
                        '\0' => {
                            return Err(EmueraError::code(
                                "エスケープ文字\\の後に文字がありません",
                            ));
                        }
                        '\n' => {}
                        's' => buf.push(' '),
                        'S' => buf.push('　'),
                        't' => buf.push('\t'),
                        'n' => buf.push('\n'),
                        other => buf.push(other),
                    }
                    st.shift_next();
                    continue;
                }
                other => {
                    buf.push(other);
                    st.shift_next();
                }
            }
        }
        Ok(buf)
    }

    pub fn read_operator(
        st: &mut StringStream,
        allow_assignment: bool,
    ) -> Result<OperatorCode, EmueraError> {
        let cur = st.current();
        st.shift_next();
        let next = st.current();
        let op = match cur {
            '+' => {
                if next == '+' {
                    st.shift_next();
                    OperatorCode::Increment
                } else {
                    OperatorCode::Plus
                }
            }
            '-' => {
                if next == '-' {
                    st.shift_next();
                    OperatorCode::Decrement
                } else {
                    OperatorCode::Minus
                }
            }
            '*' => OperatorCode::Mult,
            '/' => OperatorCode::Div,
            '%' => OperatorCode::Mod,
            '=' => {
                if next == '=' {
                    st.shift_next();
                    OperatorCode::Equal
                } else if allow_assignment {
                    OperatorCode::Assignment
                } else {
                    return Err(EmueraError::code(
                        "予期しない代入演算子'='を発見しました(等価比較には'=='を使用してください)",
                    ));
                }
            }
            '!' => {
                if next == '=' {
                    st.shift_next();
                    OperatorCode::NotEqual
                } else if next == '&' {
                    st.shift_next();
                    OperatorCode::Nand
                } else if next == '|' {
                    st.shift_next();
                    OperatorCode::Nor
                } else {
                    OperatorCode::Not
                }
            }
            '<' => {
                if next == '=' {
                    st.shift_next();
                    OperatorCode::LessEqual
                } else if next == '<' {
                    st.shift_next();
                    OperatorCode::LeftShift
                } else {
                    OperatorCode::Less
                }
            }
            '>' => {
                if next == '=' {
                    st.shift_next();
                    OperatorCode::GreaterEqual
                } else if next == '>' {
                    st.shift_next();
                    OperatorCode::RightShift
                } else {
                    OperatorCode::Greater
                }
            }
            '|' => {
                if next == '|' {
                    st.shift_next();
                    OperatorCode::Or
                } else {
                    OperatorCode::BitOr
                }
            }
            '&' => {
                if next == '&' {
                    st.shift_next();
                    OperatorCode::And
                } else {
                    OperatorCode::BitAnd
                }
            }
            '^' => {
                if next == '^' {
                    st.shift_next();
                    OperatorCode::Xor
                } else {
                    OperatorCode::BitXor
                }
            }
            '~' => OperatorCode::BitNot,
            '?' => OperatorCode::TernaryA,
            '#' => OperatorCode::TernaryB,
            _ => {
                return Err(EmueraError::code(format!(
                    "'{cur}'は演算子として認識できません"
                )));
            }
        };
        Ok(op)
    }

    pub fn read_assignment_operator(st: &mut StringStream) -> Result<OperatorCode, EmueraError> {
        let cur = st.current();
        st.shift_next();
        let next = st.current();
        let ret = match cur {
            '+' if next == '+' => Some(OperatorCode::Increment),
            '+' if next == '=' => Some(OperatorCode::Plus),
            '-' if next == '-' => Some(OperatorCode::Decrement),
            '-' if next == '=' => Some(OperatorCode::Minus),
            '*' if next == '=' => Some(OperatorCode::Mult),
            '/' if next == '=' => Some(OperatorCode::Div),
            '%' if next == '=' => Some(OperatorCode::Mod),
            '=' if next == '=' => Some(OperatorCode::Equal),
            '=' => return Ok(OperatorCode::Assignment),
            '\'' => {
                if next == '=' {
                    Some(OperatorCode::AssignmentStr)
                } else {
                    return Err(EmueraError::code("\"'\"は代入演算子として認識できません"));
                }
            }
            '<' if next == '<' => {
                st.shift_next();
                if st.current() == '=' {
                    Some(OperatorCode::LeftShift)
                } else {
                    return Err(EmueraError::code("'<'は代入演算子として認識できません"));
                }
            }
            '>' if next == '>' => {
                st.shift_next();
                if st.current() == '=' {
                    Some(OperatorCode::RightShift)
                } else {
                    return Err(EmueraError::code("'>'は代入演算子として認識できません"));
                }
            }
            '|' if next == '=' => Some(OperatorCode::BitOr),
            '&' if next == '=' => Some(OperatorCode::BitAnd),
            '^' if next == '=' => Some(OperatorCode::BitXor),
            _ => None,
        };
        let Some(op) = ret else {
            return Err(EmueraError::code(format!(
                "'{cur}'は代入演算子として認識できません"
            )));
        };
        st.shift_next();
        Ok(op)
    }

    pub fn analyse(
        st: &mut StringStream,
        end_with: LexEndWith,
        flags: LexAnalyzeFlag,
        opts: &LexOptions,
        macros: &dyn MacroProvider,
        diag: Option<(&mut DiagnosticSink, Option<&ScriptPosition>)>,
    ) -> Result<WordCollection, EmueraError> {
        let mut diag = diag;
        let mut ret = WordCollection::new();
        let mut nest_bracket_s: i32 = 0;
        let mut nest_bracket_l: i32 = 0;

        loop {
            match st.current() {
                '\n' | '\0' => break,
                ' ' | '\t' => {
                    st.shift_next();
                    continue;
                }
                '　' => {
                    if !opts.system_allow_full_space {
                        return Err(EmueraError::code(
                            "字句解析中に予期しない全角スペースを発見しました(この警告はシステムオプション「全角スペースをホワイトスペースに含める」により無視できます)",
                        ));
                    }
                    st.shift_next();
                    continue;
                }
                '0'..='9' => {
                    ret.add(Word::LiteralInt(Self::read_int64(st, false)?));
                }
                c @ ('>' | '+' | '-' | '*' | '/' | '%' | '=' | '!' | '<' | '|' | '&' | '^'
                | '~' | '?' | '#') => {
                    if c == '>' && end_with == LexEndWith::GreaterThan {
                        break;
                    }
                    if nest_bracket_s == 0
                        && nest_bracket_l == 0
                        && (end_with == LexEndWith::Operator
                            || (end_with == LexEndWith::Percent && c == '%')
                            || (end_with == LexEndWith::Question && c == '?'))
                    {
                        break;
                    }
                    let op = Self::read_operator(
                        st,
                        flags.contains(LexAnalyzeFlag::ALLOW_ASSIGNMENT),
                    )?;
                    ret.add(Word::Operator(op));
                }
                ')' => {
                    ret.add(Word::Symbol(')'));
                    nest_bracket_s -= 1;
                    st.shift_next();
                    continue;
                }
                ']' => {
                    ret.add(Word::Symbol(']'));
                    nest_bracket_l -= 1;
                    st.shift_next();
                    continue;
                }
                '(' => {
                    ret.add(Word::Symbol('('));
                    nest_bracket_s += 1;
                    st.shift_next();
                    continue;
                }
                '[' => {
                    if st.next() == '[' {
                        if !opts.has_rename_dic {
                            return Err(EmueraError::code(
                                "字句解析中に予期しない文字\"[[\"を発見しました",
                            ));
                        }
                        let start = st.position();
                        let Some(find) = st.find_str("]]") else {
                            return Err(EmueraError::code("対応する\"]]\"のない\"[[\"です"));
                        };
                        if find == 2 {
                            return Err(EmueraError::code("空の[[]]です"));
                        }
                        let key = st.substring(start, find + 2);
                        return Err(EmueraError::code(format!(
                            "字句解析中に置換(rename)できない符号{key}を発見しました"
                        )));
                    }
                    ret.add(Word::Symbol('['));
                    nest_bracket_l += 1;
                    st.shift_next();
                    continue;
                }
                ':' => {
                    ret.add(Word::Symbol(':'));
                    st.shift_next();
                    continue;
                }
                ',' => {
                    if end_with == LexEndWith::Comma && nest_bracket_s == 0 {
                        break;
                    }
                    ret.add(Word::Symbol(','));
                    st.shift_next();
                    continue;
                }
                '\'' => {
                    if flags.contains(LexAnalyzeFlag::ALLOW_SINGLE_QUOTATION_STR) {
                        st.shift_next();
                        let s = Self::read_string(st, StrEndWith::SingleQuotation)?;
                        if st.current() != '\'' {
                            return Err(EmueraError::code("'が閉じられていません"));
                        }
                        st.shift_next();
                        ret.add(Word::LiteralStr(s));
                    } else if flags.contains(LexAnalyzeFlag::ANALYZE_PRINT_V) {
                        st.shift_next();
                        ret.add(Word::LiteralStr(Self::read_string(st, StrEndWith::Comma)?));
                        if st.current() == ',' {
                            if end_with == LexEndWith::Comma && nest_bracket_s == 0 {
                                break;
                            }
                            ret.add(Word::Symbol(','));
                            st.shift_next();
                            continue;
                        }
                        break;
                    } else {
                        if end_with == LexEndWith::Operator
                            && nest_bracket_s == 0
                            && nest_bracket_l == 0
                            && st.next() == '='
                        {
                            break;
                        }
                        return Err(EmueraError::code(
                            "字句解析中に予期しない文字'''を発見しました",
                        ));
                    }
                }
                '}' => {
                    if end_with == LexEndWith::RightCurlyBrace {
                        break;
                    }
                    return Err(EmueraError::code(
                        "字句解析中に予期しない文字'}'を発見しました",
                    ));
                }
                '"' => {
                    st.shift_next();
                    let s = Self::read_string(st, StrEndWith::DoubleQuotation)?;
                    if st.current() != '"' {
                        return Err(EmueraError::code("\"が閉じられていません"));
                    }
                    st.shift_next();
                    ret.add(Word::LiteralStr(s));
                }
                '@' => {
                    if st.next() != '"' {
                        ret.add(Word::Symbol('@'));
                        st.shift_next();
                        continue;
                    }
                    st.shift_next();
                    st.shift_next();
                    let form = Self::analyse_formatted_string(
                        st,
                        FormStrEndWith::DoubleQuotation,
                        false,
                        opts,
                        macros,
                        diag.as_mut().map(|(d, p)| (&mut **d, *p)),
                    )?;
                    if st.current() != '"' {
                        return Err(EmueraError::code("\"が閉じられていません"));
                    }
                    st.shift_next();
                    ret.add(Word::StrForm(form));
                }
                '.' => {
                    ret.add(Word::Symbol('.'));
                    st.shift_next();
                    continue;
                }
                '\\' => {
                    if st.next() != '@' {
                        return Err(EmueraError::code(
                            "字句解析中に予期しない文字'\\'を発見しました",
                        ));
                    }
                    st.jump(2);
                    let sub = Self::analyse_yen_at(
                        st,
                        opts,
                        macros,
                        diag.as_mut().map(|(d, p)| (&mut **d, *p)),
                    )?;
                    ret.add(Word::StrForm(StrFormWord {
                        strs: vec![String::new(), String::new()],
                        sub_words: vec![sub],
                    }));
                }
                '{' | '$' => {
                    let c = st.current();
                    return Err(EmueraError::code(format!(
                        "字句解析中に予期しない文字'{c}'を発見しました"
                    )));
                }
                ';' => {
                    if (st.current_equal_to(";#;") && opts.debug_mode)
                        || st.current_equal_to(";!;")
                        || st.current_equal_to(";^;")
                    {
                        st.jump(3);
                        continue;
                    }
                    st.seek_end();
                    break;
                }
                _ => {
                    let id = Self::read_single_identifier(st, opts)?;
                    ret.add(Word::Identifier(id));
                }
            }
        }

        if nest_bracket_s < 0 {
            return Err(EmueraError::code(
                "字句解析中に対応する'('のない')'を発見しました",
            ));
        } else if nest_bracket_s > 0 {
            return Err(EmueraError::code(
                "字句解析中に対応する')'のない'('を発見しました",
            ));
        }
        if nest_bracket_l < 0 {
            return Err(EmueraError::code(
                "字句解析中に対応する'['のない']'を発見しました",
            ));
        } else if nest_bracket_l > 0 {
            return Err(EmueraError::code(
                "字句解析中に対応する']'のない'['を発見しました",
            ));
        }

        if opts.use_macro {
            return expand_macro(ret, macros);
        }
        Ok(ret)
    }

    pub fn analyse_formatted_string(
        st: &mut StringStream,
        end_with: FormStrEndWith,
        trim: bool,
        opts: &LexOptions,
        macros: &dyn MacroProvider,
        mut diag: Option<(&mut DiagnosticSink, Option<&ScriptPosition>)>,
    ) -> Result<StrFormWord, EmueraError> {
        let mut strs = Vec::new();
        let mut sub_words = Vec::new();
        let mut buf = String::new();

        loop {
            let cur = st.current();
            match cur {
                '\n' | '\0' => break,
                '"' if end_with == FormStrEndWith::DoubleQuotation => break,
                '#' if end_with == FormStrEndWith::Sharp => break,
                ',' if matches!(
                    end_with,
                    FormStrEndWith::Comma | FormStrEndWith::LeftParenthesisBracketCommaSemicolon
                ) =>
                {
                    break;
                }
                '(' | '[' | ';'
                    if end_with == FormStrEndWith::LeftParenthesisBracketCommaSemicolon =>
                {
                    break;
                }
                '%' => {
                    strs.push(std::mem::take(&mut buf));
                    st.shift_next();
                    let wc = Self::analyse(
                        st,
                        LexEndWith::Percent,
                        LexAnalyzeFlag::NONE,
                        opts,
                        macros,
                        diag.as_mut().map(|(d, p)| (&mut **d, *p)),
                    )?;
                    if st.current() != '%' {
                        return Err(EmueraError::code(
                            "'%'が使われましたが対応する'%'が見つかりません",
                        ));
                    }
                    sub_words.push(SubWord::Percent {
                        words: wc,
                        is_macro: false,
                    });
                }
                '{' => {
                    strs.push(std::mem::take(&mut buf));
                    st.shift_next();
                    let wc = Self::analyse(
                        st,
                        LexEndWith::RightCurlyBrace,
                        LexAnalyzeFlag::NONE,
                        opts,
                        macros,
                        diag.as_mut().map(|(d, p)| (&mut **d, *p)),
                    )?;
                    if st.current() != '}' {
                        return Err(EmueraError::code(
                            "'{'が使われましたが対応する'}'が見つかりません",
                        ));
                    }
                    sub_words.push(SubWord::CurlyBrace {
                        words: wc,
                        is_macro: false,
                    });
                }
                '*' | '+' | '=' | '/' | '$'
                    if !opts.system_ignore_triple_symbol && st.triple_symbol() =>
                {
                    strs.push(std::mem::take(&mut buf));
                    st.jump(3);
                    sub_words.push(SubWord::TripleSymbol {
                        code: cur,
                        is_macro: false,
                    });
                    continue;
                }
                '\\' => {
                    st.shift_next();
                    let esc = st.current();
                    match esc {
                        '\0' => {
                            return Err(EmueraError::code(
                                "エスケープ文字\\の後に文字がありません",
                            ));
                        }
                        '\n' => {}
                        's' => buf.push(' '),
                        'S' => buf.push('　'),
                        't' => buf.push('\t'),
                        'n' => buf.push('\n'),
                        '@' => {
                            if matches!(end_with, FormStrEndWith::YenAt | FormStrEndWith::Sharp) {
                                break;
                            }
                            strs.push(std::mem::take(&mut buf));
                            st.shift_next();
                            sub_words.push(Self::analyse_yen_at(
                                st,
                                opts,
                                macros,
                                diag.as_mut().map(|(d, p)| (&mut **d, *p)),
                            )?);
                            continue;
                        }
                        other => {
                            buf.push(other);
                            st.shift_next();
                            continue;
                        }
                    }
                }
                other => buf.push(other),
            }
            st.shift_next();
        }
        strs.push(buf);

        if trim && !strs.is_empty() {
            strs[0] = strs[0].trim_start_matches([' ', '\t']).to_string();
            if let Some(last) = strs.last_mut() {
                *last = last.trim_end_matches([' ', '\t']).to_string();
            }
        }
        Ok(StrFormWord { strs, sub_words })
    }

    pub fn analyse_yen_at(
        st: &mut StringStream,
        opts: &LexOptions,
        macros: &dyn MacroProvider,
        mut diag: Option<(&mut DiagnosticSink, Option<&ScriptPosition>)>,
    ) -> Result<SubWord, EmueraError> {
        let cond = Self::analyse(
            st,
            LexEndWith::Question,
            LexAnalyzeFlag::NONE,
            opts,
            macros,
            diag.as_mut().map(|(d, p)| (&mut **d, *p)),
        )?;
        if st.current() != '?' {
            return Err(EmueraError::code(
                "'\\@'が使われましたが対応する'?'が見つかりません",
            ));
        }
        st.shift_next();
        let left = Self::analyse_formatted_string(
            st,
            FormStrEndWith::Sharp,
            true,
            opts,
            macros,
            diag.as_mut().map(|(d, p)| (&mut **d, *p)),
        )?;
        if st.current() != '#' {
            if st.current() != '@' {
                return Err(EmueraError::code(
                    "'\\@','?'が使われましたが対応する'#'が見つかりません",
                ));
            }
            st.shift_next();
            if let Some((d, pos)) = diag {
                d.warn(
                    "'\\@','?'が使われましたが対応する'#'が見つかりません",
                    pos.cloned(),
                    WarningLevel::Warn,
                );
            }
            return Ok(SubWord::YenAt {
                cond,
                left,
                right: None,
                is_macro: false,
            });
        }
        st.shift_next();
        let right = Self::analyse_formatted_string(
            st,
            FormStrEndWith::YenAt,
            true,
            opts,
            macros,
            diag.as_mut().map(|(d, p)| (&mut **d, *p)),
        )?;
        if st.current() != '@' {
            return Err(EmueraError::code(
                "'\\@','?','#'が使われましたが対応する'\\@'が見つかりません",
            ));
        }
        st.shift_next();
        Ok(SubWord::YenAt {
            cond,
            left,
            right: Some(right),
            is_macro: false,
        })
    }
}

fn expand_macro(
    mut wc: WordCollection,
    macros: &dyn MacroProvider,
) -> Result<WordCollection, EmueraError> {
    wc.pointer = 0;
    let mut count = 0;
    while !wc.eol() {
        let id_str = match wc.current_word() {
            Word::Identifier(s) => s.clone(),
            _ => {
                wc.shift_next();
                continue;
            }
        };
        let Some(macro_def) = macros.get_macro(&id_str) else {
            wc.shift_next();
            continue;
        };
        count += 1;
        if count > MAX_EXPAND_MACRO {
            return Err(EmueraError::code(format!(
                "マクロの展開数が1文あたりの上限{MAX_EXPAND_MACRO}を超えました(自己参照・循環参照のおそれ)"
            )));
        }
        if !macro_def.has_arguments() {
            wc.remove();
            wc.insert_range(&macro_def.statement);
            continue;
        }
        wc = expand_functionlike_macro(macro_def, wc)?;
    }
    wc.pointer = 0;
    Ok(wc)
}

fn expand_functionlike_macro(
    macro_def: &DefineMacro,
    mut wc: WordCollection,
) -> Result<WordCollection, EmueraError> {
    let macro_start = wc.pointer;
    wc.shift_next();
    if wc.current_word().word_type() != '(' {
        return Err(EmueraError::code(format!(
            "関数形式のマクロ{}に引数がありません",
            macro_def.keyword
        )));
    }
    let mut macro_wc = macro_def.statement.clone();
    let mut args = Vec::with_capacity(macro_def.arg_count);

    for i in 0..macro_def.arg_count {
        let mut nest_s = 0usize;
        let mut arg_wc = WordCollection::new();
        loop {
            wc.shift_next();
            if wc.eol() {
                return Err(EmueraError::code(format!(
                    "関数形式のマクロ{}の用法が正しくありません",
                    macro_def.keyword
                )));
            }
            let entry = wc.current().cloned().unwrap();
            if let Word::Symbol(sym) = entry.word {
                match sym {
                    '(' => nest_s += 1,
                    ')' => {
                        if nest_s > 0 {
                            nest_s -= 1;
                        } else {
                            if i != macro_def.arg_count - 1 {
                                return Err(EmueraError::code(format!(
                                    "関数形式のマクロ{}の引数の数が正しくありません",
                                    macro_def.keyword
                                )));
                            }
                            if arg_wc.collection.is_empty() {
                                return Err(EmueraError::code(format!(
                                    "関数形式のマクロ{}の引数を省略することはできません",
                                    macro_def.keyword
                                )));
                            }
                            args.push(arg_wc);
                            return finish_functionlike_macro(
                                macro_def, &mut wc, macro_start, &mut macro_wc, &args,
                            );
                        }
                    }
                    ',' if nest_s == 0 => {
                        if arg_wc.collection.is_empty() {
                            return Err(EmueraError::code(format!(
                                "関数形式のマクロ{}の引数を省略することはできません",
                                macro_def.keyword
                            )));
                        }
                        args.push(arg_wc);
                        break;
                    }
                    _ => {}
                }
            }
            arg_wc.add_entry(entry);
        }
    }

    finish_functionlike_macro(macro_def, &mut wc, macro_start, &mut macro_wc, &args)
}

fn finish_functionlike_macro(
    macro_def: &DefineMacro,
    wc: &mut WordCollection,
    macro_start: usize,
    macro_wc: &mut WordCollection,
    args: &[WordCollection],
) -> Result<WordCollection, EmueraError> {
    if wc.current_word().word_type() != ')' {
        return Err(EmueraError::code(format!(
            "関数形式のマクロ{}の用法が正しくありません",
            macro_def.keyword
        )));
    }
    let macro_len = wc.pointer - macro_start + 1;
    wc.pointer = macro_start;
    for _ in 0..macro_len {
        wc.collection.remove(macro_start);
    }
    macro_wc.pointer = 0;
    while !macro_wc.eol() {
        if let Word::MacroArg(idx) = macro_wc.current_word().clone() {
            macro_wc.remove();
            macro_wc.insert_range(&args[idx]);
            macro_wc.pointer += args[idx].collection.len();
        } else {
            macro_wc.shift_next();
        }
    }
    wc.insert_range(macro_wc);
    wc.pointer = macro_start;
    Ok(wc.clone())
}

fn parse_radix_i64(s: &str, radix: u32) -> Result<i64, EmueraError> {
    if radix == 10 {
        return match s.parse::<i64>() {
            Ok(v) => Ok(v),
            Err(e) => {
                use std::num::IntErrorKind;
                match e.kind() {
                    IntErrorKind::PosOverflow | IntErrorKind::NegOverflow => {
                        Err(EmueraError::code(format!(
                            "\"{s}\"は64ビット符号付き整数の範囲を超えています"
                        )))
                    }
                    _ => Err(EmueraError::code(format!("\"{s}\"は整数値に変換できません"))),
                }
            }
        };
    }

    let (neg, digits) = if let Some(rest) = s.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = s.strip_prefix('+') {
        (false, rest)
    } else {
        (false, s)
    };
    if digits.is_empty() {
        return Err(EmueraError::code(format!("\"{s}\"は整数値に変換できません")));
    }

    // Matches .NET `Convert.ToInt64(str, 16|2)` where unsigned 64-bit hex/bin values wrap to `i64`
    // unless overflowing `u64` (sign-less 64-bit literals like 0xFFFFFFFFFFFFFFFF -> -1).
    let val_u64 = u64::from_str_radix(digits, radix).map_err(|e| {
        use std::num::IntErrorKind;
        match e.kind() {
            IntErrorKind::PosOverflow => EmueraError::code(format!(
                "\"{s}\"は64ビット符号付き整数の範囲を超えています"
            )),
            _ => EmueraError::code(format!("\"{s}\"は整数値に変換できません")),
        }
    })?;

    if neg {
        Ok((val_u64 as i64).wrapping_neg())
    } else {
        Ok(val_u64 as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct MapMacros(HashMap<String, DefineMacro>);
    impl MacroProvider for MapMacros {
        fn get_macro(&self, name: &str) -> Option<&DefineMacro> {
            self.0.get(name)
        }
    }

    #[test]
    fn read_integers_and_v24_numeric_check() {
        let mut st = StringStream::new("0xFF");
        assert_eq!(LexicalAnalyzer::read_int64(&mut st, false).unwrap(), 255);

        let mut st_bin = StringStream::new("0b10101");
        assert_eq!(LexicalAnalyzer::read_int64(&mut st_bin, false).unwrap(), 21);

        let mut st_exp = StringStream::new("3p4");
        assert_eq!(LexicalAnalyzer::read_int64(&mut st_exp, false).unwrap(), 48);

        let mut st_dec_exp = StringStream::new("2e3");
        assert_eq!(
            LexicalAnalyzer::read_int64(&mut st_dec_exp, false).unwrap(),
            2000
        );

        // v24: non-numeric inputs return Ok(false) rather than Err
        for invalid in &["", "abc", "0x", "12e"] {
            let mut s = StringStream::new(invalid);
            assert!(!LexicalAnalyzer::numeric_check(&mut s).unwrap());
        }
        // C# readDigits throws inside NumericCheck (Survey NUMOVER06_ISNUMERIC_I64_OVERFLOW).
        for fault in &["-", "0b102", "9223372036854775808"] {
            let mut s = StringStream::new(fault);
            assert!(LexicalAnalyzer::numeric_check(&mut s).is_err(), "{fault}");
        }
        let mut valid = StringStream::new("0x1A");
        assert!(LexicalAnalyzer::numeric_check(&mut valid).unwrap());
        assert!(valid.eos());
    }

    #[test]
    fn operator_priorities_and_assignment_ops() {
        assert!(OperatorCode::Mult.priority() > OperatorCode::Plus.priority());
        assert!(OperatorCode::Plus.priority() > OperatorCode::LeftShift.priority());
        assert!(OperatorCode::LeftShift.priority() > OperatorCode::Less.priority());
        assert!(OperatorCode::Less.priority() > OperatorCode::Equal.priority());
        assert!(OperatorCode::Equal.priority() > OperatorCode::BitAnd.priority());
        assert!(OperatorCode::BitAnd.priority() > OperatorCode::And.priority());
        assert!(OperatorCode::And.priority() > OperatorCode::TernaryB.priority());
        assert!(OperatorCode::TernaryB.priority() > OperatorCode::TernaryA.priority());

        let mut st = StringStream::new("'=");
        assert_eq!(
            LexicalAnalyzer::read_assignment_operator(&mut st).unwrap(),
            OperatorCode::AssignmentStr
        );
        let mut st2 = StringStream::new("<<=");
        assert_eq!(
            LexicalAnalyzer::read_assignment_operator(&mut st2).unwrap(),
            OperatorCode::LeftShift
        );
    }

    #[test]
    fn lex_formatted_string_and_macro_expansion() {
        let mut macros = HashMap::new();
        let mut st_m = StringStream::new("10 + 20");
        let wc_m = LexicalAnalyzer::analyse(
            &mut st_m,
            LexEndWith::EoL,
            LexAnalyzeFlag::NONE,
            &LexOptions::default(),
            &NoMacros,
            None,
        )
        .unwrap();
        macros.insert("VAL".to_string(), DefineMacro::new("VAL", wc_m, 0));

        let opts = LexOptions {
            use_macro: true,
            ..LexOptions::default()
        };
        let mut st = StringStream::new("VAL * 2");
        let wc = LexicalAnalyzer::analyse(
            &mut st,
            LexEndWith::EoL,
            LexAnalyzeFlag::NONE,
            &opts,
            &MapMacros(macros),
            None,
        )
        .unwrap();
        assert_eq!(
            wc.collection.iter().map(|e| &e.word).collect::<Vec<_>>(),
            vec![
                &Word::LiteralInt(10),
                &Word::Operator(OperatorCode::Plus),
                &Word::LiteralInt(20),
                &Word::Operator(OperatorCode::Mult),
                &Word::LiteralInt(2),
            ]
        );

        let mut st_f = StringStream::new(r#"@"A:{X}%S%***\@F?Y#N\@\s""#);
        let wc_f = LexicalAnalyzer::analyse(
            &mut st_f,
            LexEndWith::EoL,
            LexAnalyzeFlag::NONE,
            &LexOptions::default(),
            &NoMacros,
            None,
        )
        .unwrap();
        assert_eq!(wc_f.collection.len(), 1);
        match &wc_f.collection[0].word {
            Word::StrForm(sf) => {
                assert_eq!(sf.sub_words.len(), 4);
                assert!(matches!(sf.sub_words[0], SubWord::CurlyBrace { .. }));
                assert!(matches!(sf.sub_words[1], SubWord::Percent { .. }));
                assert!(matches!(
                    sf.sub_words[2],
                    SubWord::TripleSymbol { code: '*', .. }
                ));
                assert!(matches!(sf.sub_words[3], SubWord::YenAt { .. }));
                assert_eq!(sf.strs.last().unwrap(), " ");
            }
            other => panic!("expected StrForm, got {other:?}"),
        }
    }

    #[test]
    fn self_referencing_macro_hits_expansion_limit() {
        let mut macros = HashMap::new();
        let mut wc = WordCollection::new();
        wc.add(Word::Identifier("LOOP".to_string()));
        macros.insert("LOOP".to_string(), DefineMacro::new("LOOP", wc, 0));

        let opts = LexOptions {
            use_macro: true,
            ..LexOptions::default()
        };
        let mut st = StringStream::new("LOOP");
        let err = LexicalAnalyzer::analyse(
            &mut st,
            LexEndWith::EoL,
            LexAnalyzeFlag::NONE,
            &opts,
            &MapMacros(macros),
            None,
        )
        .unwrap_err();
        assert!(err.to_string().contains("100"));
    }
}
