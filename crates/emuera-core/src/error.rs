use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;
use thiserror::Error;

/// Source location within an ERB/ERH/CSV/config file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScriptPosition {
    /// Shared per file: every logical line of a file points at the same allocation.
    pub filename: Arc<str>,
    pub line_no: i32,
}

impl ScriptPosition {
    pub fn new(filename: impl Into<Arc<str>>, line_no: i32) -> Self {
        Self {
            filename: filename.into(),
            line_no,
        }
    }

    pub fn file_only(filename: impl Into<Arc<str>>) -> Self {
        Self {
            filename: filename.into(),
            line_no: -1,
        }
    }

    pub fn as_ref(&self) -> PositionRef<'_> {
        PositionRef {
            filename: &self.filename,
            line_no: self.line_no,
        }
    }
}

/// Lightweight copyable reference to a source position without cloning the filename `Arc<str>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PositionRef<'a> {
    pub filename: &'a Arc<str>,
    pub line_no: i32,
}

impl<'a> PositionRef<'a> {
    pub fn new(filename: &'a Arc<str>, line_no: i32) -> Self {
        Self { filename, line_no }
    }

    pub fn to_owned(self) -> ScriptPosition {
        ScriptPosition {
            filename: self.filename.clone(),
            line_no: self.line_no,
        }
    }
}

impl<'a> From<&'a ScriptPosition> for PositionRef<'a> {
    fn from(pos: &'a ScriptPosition) -> Self {
        Self {
            filename: &pos.filename,
            line_no: pos.line_no,
        }
    }
}

impl fmt::Display for ScriptPosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line_no < 0 {
            write!(f, "{}", self.filename)
        } else {
            write!(f, "{}:{}", self.filename, self.line_no)
        }
    }
}

/// Warning severity level matching `ParserMediator.Warn` levels 0..=3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(i32)]
pub enum WarningLevel {
    Info = 0,
    Warn = 1,
    Error = 2,
    Fatal = 3,
}

impl WarningLevel {
    pub fn as_i32(self) -> i32 {
        self as i32
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Warning {
    pub message: String,
    pub position: Option<ScriptPosition>,
    pub level: WarningLevel,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(pos) = &self.position {
            write!(f, "[{:?}] {}: {}", self.level, pos, self.message)
        } else {
            write!(f, "[{:?}] {}", self.level, self.message)
        }
    }
}

/// Non-global replacement for `ParserMediator`'s static warning list.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiagnosticSink {
    warnings: Vec<Warning>,
    pub min_level: i32,
    pub analysis_mode: bool,
}

impl DiagnosticSink {
    pub fn new(min_level: i32, analysis_mode: bool) -> Self {
        Self {
            warnings: Vec::new(),
            min_level,
            analysis_mode,
        }
    }

    pub fn warn(
        &mut self,
        message: impl Into<String>,
        position: Option<ScriptPosition>,
        level: WarningLevel,
    ) {
        if level.as_i32() < self.min_level && !self.analysis_mode {
            return;
        }
        self.warnings.push(Warning {
            message: message.into(),
            position,
            level,
        });
    }

    pub fn has_warnings(&self) -> bool {
        !self.warnings.is_empty()
    }

    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    pub fn drain(&mut self) -> Vec<Warning> {
        std::mem::take(&mut self.warnings)
    }

    pub fn clear(&mut self) {
        self.warnings.clear();
    }
}

#[derive(Debug, Error)]
pub enum EmueraError {
    #[error("{message}")]
    Code {
        message: String,
        position: Option<ScriptPosition>,
    },

    #[error("Internal error: {message}")]
    Exe {
        message: String,
        position: Option<ScriptPosition>,
    },

    #[error("Not implemented: {message}")]
    NotImpl {
        message: String,
        position: Option<ScriptPosition>,
    },

    #[error("{message}")]
    IdentifierNotFound {
        name: String,
        message: String,
        position: Option<ScriptPosition>,
    },

    /// A .NET exception C# Emuera does not catch as CodeEE (it reports "予期しないエラー").
    /// `message` is `{exception type}:{exception message}`, as C# prints it.
    #[error("{message}")]
    Unexpected {
        message: String,
        position: Option<ScriptPosition>,
    },

    #[error("File error: {message}")]
    File { message: String },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl EmueraError {
    pub fn code(message: impl Into<String>) -> Self {
        Self::Code {
            message: message.into(),
            position: None,
        }
    }

    pub fn code_at(message: impl Into<String>, position: ScriptPosition) -> Self {
        Self::Code {
            message: message.into(),
            position: Some(position),
        }
    }

    pub fn exe(message: impl Into<String>) -> Self {
        Self::Exe {
            message: message.into(),
            position: None,
        }
    }

    /// C# `IndexOutOfRangeException` from indexing a .NET array out of range.
    pub fn index_out_of_range() -> Self {
        Self::Unexpected {
            message: "System.IndexOutOfRangeException:インデックスが配列の境界外です。".to_owned(),
            position: None,
        }
    }

    /// C# `NullReferenceException` from dereferencing a missing object.
    pub fn null_reference() -> Self {
        Self::Unexpected {
            message: "System.NullReferenceException:オブジェクト参照がオブジェクト インスタンスに設定されていません。".to_owned(),
            position: None,
        }
    }

    pub fn position(&self) -> Option<&ScriptPosition> {
        match self {
            Self::Code { position, .. }
            | Self::Exe { position, .. }
            | Self::NotImpl { position, .. }
            | Self::Unexpected { position, .. }
            | Self::IdentifierNotFound { position, .. } => position.as_ref(),
            Self::File { .. } | Self::Io(_) => None,
        }
    }
}
