use crate::methods::id::BuiltinMethodId;
use crate::value::ValueType;
use emuera_core::OperatorCode;
use emuera_data::VariableCode;
use serde::{Deserialize, Serialize};

/// Target storage descriptor for a variable reference.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "SavedVarTarget", into = "SavedVarTarget")]
pub enum VarTarget {
    Builtin(VariableCode),
    Local {
        code: VariableCode,
        sub_key: Option<Box<str>>,
        slot: u32,
    },
    UserGlobal { name: Box<str>, slot: u32 },
    UserChara {
        name: Box<str>,
        slot: u32,
    },
    UserPrivate { name: Box<str>, slot: u32 },
}

#[derive(PartialEq, Eq, Hash)]
enum TargetIdentity<'a> {
    Builtin(VariableCode),
    Local(VariableCode, Option<&'a str>),
    Global(&'a str),
    Chara(&'a str, u32),
    Private(&'a str),
}

impl VarTarget {
    fn identity(&self) -> TargetIdentity<'_> {
        match self {
            Self::Builtin(code) => TargetIdentity::Builtin(*code),
            Self::Local { code, sub_key, .. } => TargetIdentity::Local(*code, sub_key.as_deref()),
            Self::UserGlobal { name, .. } => TargetIdentity::Global(name),
            Self::UserChara { name, slot } => TargetIdentity::Chara(name, *slot),
            Self::UserPrivate { name, .. } => TargetIdentity::Private(name),
        }
    }
}

impl PartialEq for VarTarget {
    fn eq(&self, other: &Self) -> bool {
        self.identity() == other.identity()
    }
}

impl Eq for VarTarget {}

impl std::hash::Hash for VarTarget {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.identity().hash(state);
    }
}

// Slot indices are link-time data. Persist the historical name-based descriptors.
#[derive(Serialize, Deserialize)]
enum SavedVarTarget {
    Builtin(VariableCode),
    Local {
        code: VariableCode,
        sub_key: Option<Box<str>>,
    },
    UserGlobal(Box<str>),
    UserChara {
        name: Box<str>,
        slot: u32,
    },
    UserPrivate(Box<str>),
}

impl From<VarTarget> for SavedVarTarget {
    fn from(value: VarTarget) -> Self {
        match value {
            VarTarget::Builtin(c) => Self::Builtin(c),
            VarTarget::Local { code, sub_key, .. } => Self::Local { code, sub_key },
            VarTarget::UserGlobal { name, .. } => Self::UserGlobal(name),
            VarTarget::UserPrivate { name, .. } => Self::UserPrivate(name),
            VarTarget::UserChara { name, slot } => Self::UserChara { name, slot },
        }
    }
}

impl From<SavedVarTarget> for VarTarget {
    fn from(value: SavedVarTarget) -> Self {
        match value {
            SavedVarTarget::Builtin(c) => Self::Builtin(c),
            SavedVarTarget::Local { code, sub_key } => Self::Local { code, sub_key, slot: u32::MAX },
            SavedVarTarget::UserGlobal(name) => Self::UserGlobal { name, slot: u32::MAX },
            SavedVarTarget::UserPrivate(name) => Self::UserPrivate { name, slot: u32::MAX },
            SavedVarTarget::UserChara { name, slot } => Self::UserChara { name, slot },
        }
    }
}

/// Variable reference expression (`VariableTerm` / `VariableNoArgTerm`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableRef {
    pub target: VarTarget,
    pub args: Box<[Expr]>,
    pub is_no_arg: bool,
    pub value_type: ValueType,
    pub is_const: bool,
    pub is_calc: bool,
    pub is_chara: bool,
    pub is_ref: bool,
    /// Array dimensions excluding any character index (`0`, `1`, `2`, `3`).
    pub dimensions: u8,
}

impl VariableRef {
    pub fn name(&self) -> &str {
        match &self.target {
            VarTarget::Builtin(c) | VarTarget::Local { code: c, .. } => c.canonical_name(),
            VarTarget::UserGlobal { name: n, .. }
            | VarTarget::UserChara { name: n, .. }
            | VarTarget::UserPrivate { name: n, .. } => n,
        }
    }

    pub fn var_code(&self) -> Option<VariableCode> {
        match self.target {
            VarTarget::Builtin(c) | VarTarget::Local { code: c, .. } => Some(c),
            VarTarget::UserGlobal { .. } | VarTarget::UserChara { .. } | VarTarget::UserPrivate { .. } => {
                None
            }
        }
    }

    pub fn is_mutable_int(&self) -> bool {
        self.value_type == ValueType::Int && !self.is_no_arg && !self.is_const && !self.is_calc
    }
}

/// Alignment for `{expr, width, LEFT|RIGHT}` and `%str, width, LEFT|RIGHT%`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Align {
    Left,
    Right,
}

/// Built-in triple-symbol shorthands inside `StrForm` (`***`, `+++`, `===`, `///`, `$$$`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TripleSymbolKind {
    NameTarget,     // ***
    CallnameMaster, // +++
    CallnamePlayer, // ===
    NameAssi,       // ///
    CallnameTarget, // $$$
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrFormPart {
    IntExpr {
        expr: Box<Expr>,
        width: Option<Box<Expr>>,
        align: Align,
    },
    StrExpr {
        expr: Box<Expr>,
        width: Option<Box<Expr>>,
        align: Align,
    },
    Ternary {
        cond: Box<Expr>,
        left: StrFormExpr,
        right: StrFormExpr,
    },
    TripleSymbol(TripleSymbolKind),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StrFormExpr {
    pub literals: Box<[Box<str>]>,
    pub parts: Box<[StrFormPart]>,
}

impl StrFormExpr {
    pub fn is_const(&self) -> bool {
        self.parts.is_empty() && self.literals.len() == 1
    }

    pub fn as_const_str(&self) -> Option<&str> {
        if self.is_const() {
            Some(&self.literals[0])
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErdStrArgExpr {
    pub var_name: Box<str>,
    pub dim: u8,
    pub str_expr: Expr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TernaryExpr {
    pub cond: Expr,
    pub then_expr: Expr,
    pub else_expr: Expr,
    pub ty: ValueType,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserCallExpr {
    pub name: Box<str>,
    pub args: Box<[Option<Expr>]>,
    pub return_type: ValueType,
}

/// Expression AST node (`IOperandTerm`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Expr {
    Int(i64),
    Str(Box<str>),
    Null,
    Var(Box<VariableRef>),
    VarStrArg {
        parent_code: VariableCode,
        arg_index: i32,
        str_expr: Box<Expr>,
    },
    ErdStrArg(Box<ErdStrArgExpr>),
    Unary {
        op: OperatorCode,
        operand: Box<Expr>,
        ty: ValueType,
    },
    UnaryAfter {
        op: OperatorCode,
        operand: Box<Expr>,
    },
    Binary {
        op: OperatorCode,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        ty: ValueType,
    },
    Ternary(Box<TernaryExpr>),
    StrForm(Box<StrFormExpr>),
    BuiltinCall {
        id: BuiltinMethodId,
        args: Box<[Option<Expr>]>,
        return_type: ValueType,
    },
    UserCall(Box<UserCallExpr>),
}

impl Expr {
    pub fn value_type(&self) -> ValueType {
        match self {
            Self::Int(_)
            | Self::Null
            | Self::VarStrArg { .. }
            | Self::ErdStrArg(_)
            | Self::UnaryAfter { .. } => ValueType::Int,
            Self::Str(_) | Self::StrForm(_) => ValueType::Str,
            Self::Var(v) => v.value_type,
            Self::Unary { ty, .. } | Self::Binary { ty, .. } => *ty,
            Self::Ternary(t) => t.ty,
            Self::BuiltinCall { return_type, .. } => *return_type,
            Self::UserCall(u) => u.return_type,
        }
    }

    pub fn is_const_literal(&self) -> bool {
        matches!(self, Self::Int(_) | Self::Str(_))
    }

    pub fn as_const_int(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_const_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// `CASE` selector branch (`CaseExpression`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaseExpr {
    Normal(Expr),
    To { left: Expr, right: Expr },
    Is { op: OperatorCode, rhs: Expr },
}

impl CaseExpr {
    pub fn value_type(&self) -> ValueType {
        match self {
            Self::Normal(e) => e.value_type(),
            Self::To { left, .. } => left.value_type(),
            Self::Is { rhs, .. } => rhs.value_type(),
        }
    }
}
