//! Phase 4 runtime: console model, process state machine and system-flow scaffolding.
//!
//! Execution is decoupled from any GUI: all output goes through [`console::RuntimeConsole`] and all
//! input is requested via [`console::InputRequest`] / answered with [`console::InputResponse`].
//! There is no global mutable state; everything lives in [`process::Process`].

pub mod chara_ops;
pub mod console;
mod debug_cmd;
pub mod llm;
pub mod exec_ops;
pub mod hot_reload;
pub mod process;
pub mod save_load;
pub mod state;
pub mod system_proc;

pub use console::{
    FlowInputState,
    ButtonValue, ConsoleAlign, ConsoleStyleState, HeadlessConsole, InputRequest, InputResponse,
    InputType, OutputEvent, RuntimeConsole,
};
pub use emuera_script::{DefinedNameType, IdentifierDictionary, ValueType};
pub use emuera_content::{CbgState, ContentStore};
pub use emuera_console::{
    BackgroundImageLayer,
    CbgLayerKind, CbgLayerView, CbgViewSnapshot, SpriteLookup,
    ConsoleConfig, DisplayButton, DisplayLine, DisplayLineAlignment, DisplayPart, FrontendEvent,
    StringMeasure, StringStyle, TooltipSettings, VirtualConsole,
};
pub use llm::{AsyncLlmKind, AsyncLlmRequest, AsyncLlmResponse, AsyncLlmStatus, CompactJsonSchema,
    LlmChatTurn, LlmHistory, LlmJsonValue, LlmMemoryEntry, LlmMemoryStore, build_chara_brief, build_chara_profile};
pub use hot_reload::{HotReload, HotReloadOutcome, SourceFingerprint, SwapRejection};
pub use process::{Process, RunOutcome, RuntimeGame};
pub use save_load::{EraDataResult, EraDataState, EraSaveFileType};
pub use state::{
    BeginType, CallFrame, EventCursor, LoopRuntimeState, PendingScriptInput, PrivateSlot,
    ProcessState, ResolvedRefTarget, SavedProcessState, SystemStateCode,
};
