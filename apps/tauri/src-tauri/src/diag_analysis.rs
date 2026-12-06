//! Offline (no LLM) analysis of an ERB diagnostic.
//!
//! STUB: this file only carries the contract types so `explain_diagnostic` can be wired up.
//! The real implementation (Codex, phase 1-A) replaces this whole file at integration.

use emuera_core::ScriptPosition;
use serde::{Deserialize, Serialize};

use crate::session::AppSession;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DiagnosticAnalysis { pub category: DiagnosticCategory, pub resolved_file: Option<String>, pub line: Option<usize>, pub function: Option<FunctionExcerpt>, pub identifiers: Vec<IdentifierInfo>, pub signature: Option<BuiltinSignature>, pub quick_fixes: Vec<QuickFix> }
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)] #[serde(rename_all = "snake_case")]
pub enum DiagnosticCategory { UnknownFunction, UnknownIdentifier, ArgumentCount, ExpressionError, NameConflict, #[default] Other }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FunctionExcerpt { pub name: String, pub file: String, pub start_line: usize, pub end_line: usize, pub text: String }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IdentifierInfo { pub name: String, pub kind: IdentifierKind, pub definition: Option<SourceRef>, pub candidates: Vec<String> }
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)] #[serde(rename_all = "snake_case")]
pub enum IdentifierKind { BuiltinVariable, BuiltinFunction, BuiltinInstruction, UserFunction, UserVariable, CsvName, Macro, Unknown }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceRef { pub file: String, pub line: usize, pub text: String }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BuiltinSignature { pub name: String, pub min_args: usize, pub max_args: Option<usize>, pub summary: String }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QuickFix { pub kind: QuickFixKind, pub label: String, pub edit: Option<QuickFixEdit> }
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)] #[serde(rename_all = "snake_case")]
pub enum QuickFixKind { Rename, ShowDefinition, Signature }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QuickFixEdit { pub file: String, pub line: usize, pub original: String, pub replacement: String }

impl DiagnosticAnalysis {
    pub fn format_for_llm(&self) -> String { String::new() }
}

impl AppSession {
    pub fn analyze_diagnostic(&self, _level: &str, _message: &str, _position: Option<&ScriptPosition>) -> DiagnosticAnalysis {
        DiagnosticAnalysis::default()
    }
}
