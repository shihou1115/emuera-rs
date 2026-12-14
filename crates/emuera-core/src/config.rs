use crate::encoding::{decode_era_bytes, encode_era_str};
use crate::error::{DiagnosticSink, EmueraError, ScriptPosition, WarningLevel};
use crate::stream::split_era_lines;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DisplayWarningFlag {
    Ignore = 0,
    Later = 1,
    Once = 2,
    Display = 3,
}

impl fmt::Display for DisplayWarningFlag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Ignore => "IGNORE",
            Self::Later => "LATER",
            Self::Once => "ONCE",
            Self::Display => "DISPLAY",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReduceArgumentOnLoadFlag {
    Yes = 0,
    Once = 1,
    No = 2,
}

impl fmt::Display for ReduceArgumentOnLoadFlag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Yes => "YES",
            Self::Once => "ONCE",
            Self::No => "NO",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextDrawingMode {
    Graphics = 0,
    TextRenderer = 1,
    WinApi = 2,
}

impl fmt::Display for TextDrawingMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Graphics => "GRAPHICS",
            Self::TextRenderer => "TEXTRENDERER",
            Self::WinApi => "WINAPI",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UseLanguage {
    Japanese = 0,
    Korean = 1,
    ChineseHans = 2,
    ChineseHant = 3,
}

impl fmt::Display for UseLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Japanese => "JAPANESE",
            Self::Korean => "KOREAN",
            Self::ChineseHans => "CHINESE_HANS",
            Self::ChineseHant => "CHINESE_HANT",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextEditorType {
    Sakura = 0,
    TeraPad = 1,
    EmEditor = 2,
    UserSetting = 3,
}

impl fmt::Display for TextEditorType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Sakura => "SAKURA",
            Self::TeraPad => "TERAPAD",
            Self::EmEditor => "EMEDITOR",
            Self::UserSetting => "USER_SETTING",
        };
        f.write_str(s)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn to_packed_i64(self) -> i64 {
        ((self.r as i64 * 256) + self.g as i64) * 256 + self.b as i64
    }
}

impl fmt::Display for RgbColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{},{}", self.r, self.g, self.b)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErbConfigValue {
    Int(i64),
    Str(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConfigCode {
    IgnoreCase,
    UseRenameFile,
    UseReplaceFile,
    UseMouse,
    UseMenu,
    UseDebugCommand,
    AllowMultipleInstances,
    AutoSave,
    SizableWindow,
    TextDrawingMode,
    WindowX,
    WindowY,
    MaxLog,
    PrintCPerLine,
    PrintCLength,
    FontName,
    FontSize,
    LineHeight,
    ForeColor,
    BackColor,
    FocusColor,
    LogColor,
    FPS,
    SkipFrame,
    InfiniteLoopAlertTime,
    DisplayWarningLevel,
    DisplayReport,
    ReduceArgumentOnLoad,
    IgnoreUncalledFunction,
    FunctionNotFoundWarning,
    FunctionNotCalledWarning,
    ChangeMasterNameIfDebug,
    LastKey,
    ButtonWrap,
    SearchSubdirectory,
    SortWithFilename,
    SetWindowPos,
    WindowPosX,
    WindowPosY,
    ScrollHeight,
    SaveDataNos,
    WarnBackCompatibility,
    AllowFunctionOverloading,
    WarnFunctionOverloading,
    WindowMaximixed,
    TextEditor,
    EditorType,
    EditorArgument,
    ForbidUpdateCheck,
    UseERD,
    VarsizeDimConfig,
    CheckDuplicateIdentifier,
    ReplaceContinuationBR,
    ValidExtension,
    ZipSaveData,
    WarnNormalFunctionOverloading,
    CompatiErrorLine,
    CompatiCALLNAME,
    DebugShowWindow,
    DebugWindowTopMost,
    DebugWindowWidth,
    DebugWindowHeight,
    DebugSetWindowPos,
    DebugWindowPosX,
    DebugWindowPosY,
    UseSaveFolder,
    CompatiRAND,
    CompatiDRAWLINE,
    CompatiFunctionNoignoreCase,
    SystemAllowFullSpace,
    SystemSaveInUTF8,
    CompatiLinefeedAs1739,
    UseLanguage,
    SystemSaveInBinary,
    CompatiFuncArgAutoConvert,
    CompatiFuncArgOptional,
    AllowLongInputByMouse,
    CompatiCallEvent,
    SystemIgnoreTripleSymbol,
    CompatiSPChara,
    TimesNotRigorousCalculation,
    SystemNoTarget,
    SystemIgnoreStringSet,
    MoneyLabel,
    MoneyFirst,
    LoadLabel,
    MaxShopItem,
    DrawLineString,
    BarChar1,
    BarChar2,
    TitleMenuString0,
    TitleMenuString1,
    ComAbleDefault,
    StainDefault,
    TimeupLabel,
    ExpLvDef,
    PalamLvDef,
    PbandDef,
    RelationDef,
    UseKeyMacro,
}

impl ConfigCode {
    pub fn japanese_text(self) -> &'static str {
        match self {
            Self::IgnoreCase => "大文字小文字の違いを無視する",
            Self::UseRenameFile => "_Rename.csvを利用する",
            Self::UseReplaceFile => "_Replace.csvを利用する",
            Self::UseMouse => "マウスを使用する",
            Self::UseMenu => "メニューを使用する",
            Self::UseDebugCommand => "デバッグコマンドを使用する",
            Self::AllowMultipleInstances => "多重起動を許可する",
            Self::AutoSave => "オートセーブを行なう",
            Self::UseKeyMacro => "キーボードマクロを使用する",
            Self::SizableWindow => "ウィンドウの高さを可変にする",
            Self::TextDrawingMode => "描画インターフェース",
            Self::WindowX => "ウィンドウ幅",
            Self::WindowY => "ウィンドウ高さ",
            Self::WindowPosX => "ウィンドウ位置X",
            Self::WindowPosY => "ウィンドウ位置Y",
            Self::SetWindowPos => "起動時のウィンドウ位置を指定する",
            Self::WindowMaximixed => "起動時にウィンドウを最大化する",
            Self::MaxLog => "履歴ログの行数",
            Self::PrintCPerLine => "PRINTCを並べる数",
            Self::PrintCLength => "PRINTCの文字数",
            Self::FontName => "フォント名",
            Self::FontSize => "フォントサイズ",
            Self::LineHeight => "一行の高さ",
            Self::ForeColor => "文字色",
            Self::BackColor => "背景色",
            Self::FocusColor => "選択中文字色",
            Self::LogColor => "履歴文字色",
            Self::FPS => "フレーム毎秒",
            Self::SkipFrame => "最大スキップフレーム数",
            Self::ScrollHeight => "スクロール行数",
            Self::InfiniteLoopAlertTime => "無限ループ警告までのミリ秒数",
            Self::DisplayWarningLevel => "表示する最低警告レベル",
            Self::DisplayReport => "ロード時にレポートを表示する",
            Self::ReduceArgumentOnLoad => "ロード時に引数を解析する",
            Self::IgnoreUncalledFunction => "呼び出されなかった関数を無視する",
            Self::FunctionNotFoundWarning => "関数が見つからない警告の扱い",
            Self::FunctionNotCalledWarning => "関数が呼び出されなかった警告の扱い",
            Self::ChangeMasterNameIfDebug => "デバッグコマンドを使用した時にMASTERの名前を変更する",
            Self::ButtonWrap => "ボタンの途中で行を折りかえさない",
            Self::SearchSubdirectory => "サブディレクトリを検索する",
            Self::SortWithFilename => "読み込み順をファイル名順にソートする",
            Self::LastKey => "最終更新コード",
            Self::SaveDataNos => "表示するセーブデータ数",
            Self::WarnBackCompatibility => "eramaker互換性に関する警告を表示する",
            Self::AllowFunctionOverloading => "システム関数の上書きを許可する",
            Self::WarnFunctionOverloading => "システム関数が上書きされたとき警告を表示する",
            Self::TextEditor => "関連づけるテキストエディタ",
            Self::EditorType => "テキストエディタコマンドライン指定",
            Self::EditorArgument => "エディタに渡す行指定引数",
            Self::ForbidUpdateCheck => "UPDATECHECKを許可しない",
            Self::UseERD => "ERD機能を利用する",
            Self::VarsizeDimConfig => "VARSIZEの次元指定をERD機能に合わせる",
            Self::CheckDuplicateIdentifier => "ERDで定義した識別子とローカル変数の重複を確認する",
            Self::ReplaceContinuationBR => "行連結の改行コードの置換文字列",
            Self::ValidExtension => "LOADTEXTとSAVETEXTで使える拡張子",
            Self::ZipSaveData => "セーブデータを圧縮して保存する",
            Self::WarnNormalFunctionOverloading => "同名の非イベント関数が複数定義されたとき警告する",
            Self::CompatiErrorLine => "解釈不可能な行があっても実行する",
            Self::CompatiCALLNAME => "CALLNAMEが空文字列の時にNAMEを代入する",
            Self::UseSaveFolder => "セーブデータをsavフォルダ内に作成する",
            Self::CompatiRAND => "擬似変数RANDの仕様をeramakerに合わせる",
            Self::CompatiDRAWLINE => "DRAWLINEを常に新しい行で行う",
            Self::CompatiFunctionNoignoreCase => "関数・属性については大文字小文字を無視しない",
            Self::SystemAllowFullSpace => "全角スペースをホワイトスペースに含める",
            Self::SystemSaveInUTF8 => "セーブデータをUTF-8で保存する",
            Self::CompatiLinefeedAs1739 => "ver1739以前の非ボタン折り返しを再現する",
            Self::UseLanguage => "内部で使用する東アジア言語",
            Self::AllowLongInputByMouse => "ONEINPUT系命令でマウスによる2文字以上の入力を許可する",
            Self::CompatiCallEvent => "イベント関数のCALLを許可する",
            Self::CompatiSPChara => "SPキャラを使用する",
            Self::SystemSaveInBinary => "セーブデータをバイナリ形式で保存する",
            Self::CompatiFuncArgOptional => "ユーザー関数の全ての引数の省略を許可する",
            Self::CompatiFuncArgAutoConvert => "ユーザー関数の引数に自動的にTOSTRを補完する",
            Self::SystemIgnoreTripleSymbol => "FORM中の三連記号を展開しない",
            Self::TimesNotRigorousCalculation => "TIMESの計算をeramakerにあわせる",
            Self::SystemNoTarget => "キャラクタ変数の引数を補完しない",
            Self::SystemIgnoreStringSet => "文字列変数の代入に文字列式を強制する",
            Self::DebugShowWindow => "起動時にデバッグウインドウを表示する",
            Self::DebugWindowTopMost => "デバッグウインドウを最前面に表示する",
            Self::DebugWindowWidth => "デバッグウィンドウ幅",
            Self::DebugWindowHeight => "デバッグウィンドウ高さ",
            Self::DebugSetWindowPos => "デバッグウィンドウ位置を指定する",
            Self::DebugWindowPosX => "デバッグウィンドウ位置X",
            Self::DebugWindowPosY => "デバッグウィンドウ位置Y",
            Self::MoneyLabel => "お金の単位",
            Self::MoneyFirst => "単位の位置",
            Self::LoadLabel => "起動時簡略表示",
            Self::MaxShopItem => "販売アイテム数",
            Self::DrawLineString => "DRAWLINE文字",
            Self::BarChar1 => "BAR文字1",
            Self::BarChar2 => "BAR文字2",
            Self::TitleMenuString0 => "システムメニュー0",
            Self::TitleMenuString1 => "システムメニュー1",
            Self::ComAbleDefault => "COM_ABLE初期値",
            Self::StainDefault => "汚れの初期値",
            Self::TimeupLabel => "時間切れ表示",
            Self::ExpLvDef => "EXPLVの初期値",
            Self::PalamLvDef => "PALAMLVの初期値",
            Self::PbandDef => "PBANDの初期値",
            Self::RelationDef => "RELATIONの初期値",
        }
    }

    pub fn code_name(self) -> &'static str {
        match self {
            Self::IgnoreCase => "IgnoreCase",
            Self::UseRenameFile => "UseRenameFile",
            Self::UseReplaceFile => "UseReplaceFile",
            Self::UseMouse => "UseMouse",
            Self::UseMenu => "UseMenu",
            Self::UseDebugCommand => "UseDebugCommand",
            Self::AllowMultipleInstances => "AllowMultipleInstances",
            Self::AutoSave => "AutoSave",
            Self::UseKeyMacro => "UseKeyMacro",
            Self::SizableWindow => "SizableWindow",
            Self::TextDrawingMode => "TextDrawingMode",
            Self::WindowX => "WindowX",
            Self::WindowY => "WindowY",
            Self::WindowPosX => "WindowPosX",
            Self::WindowPosY => "WindowPosY",
            Self::SetWindowPos => "SetWindowPos",
            Self::WindowMaximixed => "WindowMaximixed",
            Self::MaxLog => "MaxLog",
            Self::PrintCPerLine => "PrintCPerLine",
            Self::PrintCLength => "PrintCLength",
            Self::FontName => "FontName",
            Self::FontSize => "FontSize",
            Self::LineHeight => "LineHeight",
            Self::ForeColor => "ForeColor",
            Self::BackColor => "BackColor",
            Self::FocusColor => "FocusColor",
            Self::LogColor => "LogColor",
            Self::FPS => "FPS",
            Self::SkipFrame => "SkipFrame",
            Self::ScrollHeight => "ScrollHeight",
            Self::InfiniteLoopAlertTime => "InfiniteLoopAlertTime",
            Self::DisplayWarningLevel => "DisplayWarningLevel",
            Self::DisplayReport => "DisplayReport",
            Self::ReduceArgumentOnLoad => "ReduceArgumentOnLoad",
            Self::IgnoreUncalledFunction => "IgnoreUncalledFunction",
            Self::FunctionNotFoundWarning => "FunctionNotFoundWarning",
            Self::FunctionNotCalledWarning => "FunctionNotCalledWarning",
            Self::ChangeMasterNameIfDebug => "ChangeMasterNameIfDebug",
            Self::ButtonWrap => "ButtonWrap",
            Self::SearchSubdirectory => "SearchSubdirectory",
            Self::SortWithFilename => "SortWithFilename",
            Self::LastKey => "LastKey",
            Self::SaveDataNos => "SaveDataNos",
            Self::WarnBackCompatibility => "WarnBackCompatibility",
            Self::AllowFunctionOverloading => "AllowFunctionOverloading",
            Self::WarnFunctionOverloading => "WarnFunctionOverloading",
            Self::TextEditor => "TextEditor",
            Self::EditorType => "EditorType",
            Self::EditorArgument => "EditorArgument",
            Self::ForbidUpdateCheck => "ForbidUpdateCheck",
            Self::UseERD => "UseERD",
            Self::VarsizeDimConfig => "VarsizeDimConfig",
            Self::CheckDuplicateIdentifier => "CheckDuplicateIdentifier",
            Self::ReplaceContinuationBR => "ReplaceContinuationBR",
            Self::ValidExtension => "ValidExtension",
            Self::ZipSaveData => "ZipSaveData",
            Self::WarnNormalFunctionOverloading => "WarnNormalFunctionOverloading",
            Self::CompatiErrorLine => "CompatiErrorLine",
            Self::CompatiCALLNAME => "CompatiCALLNAME",
            Self::UseSaveFolder => "UseSaveFolder",
            Self::CompatiRAND => "CompatiRAND",
            Self::CompatiDRAWLINE => "CompatiDRAWLINE",
            Self::CompatiFunctionNoignoreCase => "CompatiFunctionNoignoreCase",
            Self::SystemAllowFullSpace => "SystemAllowFullSpace",
            Self::SystemSaveInUTF8 => "SystemSaveInUTF8",
            Self::CompatiLinefeedAs1739 => "CompatiLinefeedAs1739",
            Self::UseLanguage => "useLanguage",
            Self::AllowLongInputByMouse => "AllowLongInputByMouse",
            Self::CompatiCallEvent => "CompatiCallEvent",
            Self::CompatiSPChara => "CompatiSPChara",
            Self::SystemSaveInBinary => "SystemSaveInBinary",
            Self::CompatiFuncArgOptional => "CompatiFuncArgOptional",
            Self::CompatiFuncArgAutoConvert => "CompatiFuncArgAutoConvert",
            Self::SystemIgnoreTripleSymbol => "SystemIgnoreTripleSymbol",
            Self::TimesNotRigorousCalculation => "TimesNotRigorousCalculation",
            Self::SystemNoTarget => "SystemNoTarget",
            Self::SystemIgnoreStringSet => "SystemIgnoreStringSet",
            Self::DebugShowWindow => "DebugShowWindow",
            Self::DebugWindowTopMost => "DebugWindowTopMost",
            Self::DebugWindowWidth => "DebugWindowWidth",
            Self::DebugWindowHeight => "DebugWindowHeight",
            Self::DebugSetWindowPos => "DebugSetWindowPos",
            Self::DebugWindowPosX => "DebugWindowPosX",
            Self::DebugWindowPosY => "DebugWindowPosY",
            Self::MoneyLabel => "MoneyLabel",
            Self::MoneyFirst => "MoneyFirst",
            Self::LoadLabel => "LoadLabel",
            Self::MaxShopItem => "MaxShopItem",
            Self::DrawLineString => "DrawLineString",
            Self::BarChar1 => "BarChar1",
            Self::BarChar2 => "BarChar2",
            Self::TitleMenuString0 => "TitleMenuString0",
            Self::TitleMenuString1 => "TitleMenuString1",
            Self::ComAbleDefault => "ComAbleDefault",
            Self::StainDefault => "StainDefault",
            Self::TimeupLabel => "TimeupLabel",
            Self::ExpLvDef => "ExpLvDef",
            Self::PalamLvDef => "PalamLvDef",
            Self::PbandDef => "pbandDef",
            Self::RelationDef => "RelationDef",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        ALL_CONFIG_CODES
            .iter()
            .find(|&&code| {
                key.eq_ignore_ascii_case(code.code_name())
                    || key.eq_ignore_ascii_case(code.japanese_text())
                    || (code == Self::CheckDuplicateIdentifier
                        && key.eq_ignore_ascii_case("ERDの識別子とローカル変数の重複を確認する"))
            })
            .copied()
    }
}

const MAIN_CONFIG_ORDER: &[ConfigCode] = &[
    ConfigCode::IgnoreCase,
    ConfigCode::UseRenameFile,
    ConfigCode::UseReplaceFile,
    ConfigCode::UseMouse,
    ConfigCode::UseMenu,
    ConfigCode::UseDebugCommand,
    ConfigCode::AllowMultipleInstances,
    ConfigCode::AutoSave,
    ConfigCode::UseKeyMacro,
    ConfigCode::SizableWindow,
    ConfigCode::TextDrawingMode,
    ConfigCode::WindowX,
    ConfigCode::WindowY,
    ConfigCode::WindowPosX,
    ConfigCode::WindowPosY,
    ConfigCode::SetWindowPos,
    ConfigCode::WindowMaximixed,
    ConfigCode::MaxLog,
    ConfigCode::PrintCPerLine,
    ConfigCode::PrintCLength,
    ConfigCode::FontName,
    ConfigCode::FontSize,
    ConfigCode::LineHeight,
    ConfigCode::ForeColor,
    ConfigCode::BackColor,
    ConfigCode::FocusColor,
    ConfigCode::LogColor,
    ConfigCode::FPS,
    ConfigCode::SkipFrame,
    ConfigCode::ScrollHeight,
    ConfigCode::InfiniteLoopAlertTime,
    ConfigCode::DisplayWarningLevel,
    ConfigCode::DisplayReport,
    ConfigCode::ReduceArgumentOnLoad,
    ConfigCode::IgnoreUncalledFunction,
    ConfigCode::FunctionNotFoundWarning,
    ConfigCode::FunctionNotCalledWarning,
    ConfigCode::ChangeMasterNameIfDebug,
    ConfigCode::ButtonWrap,
    ConfigCode::SearchSubdirectory,
    ConfigCode::SortWithFilename,
    ConfigCode::LastKey,
    ConfigCode::SaveDataNos,
    ConfigCode::WarnBackCompatibility,
    ConfigCode::AllowFunctionOverloading,
    ConfigCode::WarnFunctionOverloading,
    ConfigCode::TextEditor,
    ConfigCode::EditorType,
    ConfigCode::EditorArgument,
    ConfigCode::ForbidUpdateCheck,
    ConfigCode::UseERD,
    ConfigCode::VarsizeDimConfig,
    ConfigCode::CheckDuplicateIdentifier,
    ConfigCode::ReplaceContinuationBR,
    ConfigCode::ValidExtension,
    ConfigCode::ZipSaveData,
    ConfigCode::WarnNormalFunctionOverloading,
    ConfigCode::CompatiErrorLine,
    ConfigCode::CompatiCALLNAME,
    ConfigCode::UseSaveFolder,
    ConfigCode::CompatiRAND,
    ConfigCode::CompatiDRAWLINE,
    ConfigCode::CompatiFunctionNoignoreCase,
    ConfigCode::SystemAllowFullSpace,
    ConfigCode::SystemSaveInUTF8,
    ConfigCode::CompatiLinefeedAs1739,
    ConfigCode::UseLanguage,
    ConfigCode::AllowLongInputByMouse,
    ConfigCode::CompatiCallEvent,
    ConfigCode::CompatiSPChara,
    ConfigCode::SystemSaveInBinary,
    ConfigCode::CompatiFuncArgOptional,
    ConfigCode::CompatiFuncArgAutoConvert,
    ConfigCode::SystemIgnoreTripleSymbol,
    ConfigCode::TimesNotRigorousCalculation,
    ConfigCode::SystemNoTarget,
    ConfigCode::SystemIgnoreStringSet,
];

const DEBUG_CONFIG_ORDER: &[ConfigCode] = &[
    ConfigCode::DebugShowWindow,
    ConfigCode::DebugWindowTopMost,
    ConfigCode::DebugWindowWidth,
    ConfigCode::DebugWindowHeight,
    ConfigCode::DebugSetWindowPos,
    ConfigCode::DebugWindowPosX,
    ConfigCode::DebugWindowPosY,
];

const ALL_CONFIG_CODES: &[ConfigCode] = &[
    ConfigCode::IgnoreCase,
    ConfigCode::UseRenameFile,
    ConfigCode::UseReplaceFile,
    ConfigCode::UseMouse,
    ConfigCode::UseMenu,
    ConfigCode::UseDebugCommand,
    ConfigCode::AllowMultipleInstances,
    ConfigCode::AutoSave,
    ConfigCode::UseKeyMacro,
    ConfigCode::SizableWindow,
    ConfigCode::TextDrawingMode,
    ConfigCode::WindowX,
    ConfigCode::WindowY,
    ConfigCode::WindowPosX,
    ConfigCode::WindowPosY,
    ConfigCode::SetWindowPos,
    ConfigCode::WindowMaximixed,
    ConfigCode::MaxLog,
    ConfigCode::PrintCPerLine,
    ConfigCode::PrintCLength,
    ConfigCode::FontName,
    ConfigCode::FontSize,
    ConfigCode::LineHeight,
    ConfigCode::ForeColor,
    ConfigCode::BackColor,
    ConfigCode::FocusColor,
    ConfigCode::LogColor,
    ConfigCode::FPS,
    ConfigCode::SkipFrame,
    ConfigCode::ScrollHeight,
    ConfigCode::InfiniteLoopAlertTime,
    ConfigCode::DisplayWarningLevel,
    ConfigCode::DisplayReport,
    ConfigCode::ReduceArgumentOnLoad,
    ConfigCode::IgnoreUncalledFunction,
    ConfigCode::FunctionNotFoundWarning,
    ConfigCode::FunctionNotCalledWarning,
    ConfigCode::ChangeMasterNameIfDebug,
    ConfigCode::ButtonWrap,
    ConfigCode::SearchSubdirectory,
    ConfigCode::SortWithFilename,
    ConfigCode::LastKey,
    ConfigCode::SaveDataNos,
    ConfigCode::WarnBackCompatibility,
    ConfigCode::AllowFunctionOverloading,
    ConfigCode::WarnFunctionOverloading,
    ConfigCode::TextEditor,
    ConfigCode::EditorType,
    ConfigCode::EditorArgument,
    ConfigCode::ForbidUpdateCheck,
    ConfigCode::UseERD,
    ConfigCode::VarsizeDimConfig,
    ConfigCode::CheckDuplicateIdentifier,
    ConfigCode::ReplaceContinuationBR,
    ConfigCode::ValidExtension,
    ConfigCode::ZipSaveData,
    ConfigCode::WarnNormalFunctionOverloading,
    ConfigCode::CompatiErrorLine,
    ConfigCode::CompatiCALLNAME,
    ConfigCode::UseSaveFolder,
    ConfigCode::CompatiRAND,
    ConfigCode::CompatiDRAWLINE,
    ConfigCode::CompatiFunctionNoignoreCase,
    ConfigCode::SystemAllowFullSpace,
    ConfigCode::SystemSaveInUTF8,
    ConfigCode::CompatiLinefeedAs1739,
    ConfigCode::UseLanguage,
    ConfigCode::AllowLongInputByMouse,
    ConfigCode::CompatiCallEvent,
    ConfigCode::CompatiSPChara,
    ConfigCode::SystemSaveInBinary,
    ConfigCode::CompatiFuncArgOptional,
    ConfigCode::CompatiFuncArgAutoConvert,
    ConfigCode::SystemIgnoreTripleSymbol,
    ConfigCode::TimesNotRigorousCalculation,
    ConfigCode::SystemNoTarget,
    ConfigCode::SystemIgnoreStringSet,
    ConfigCode::DebugShowWindow,
    ConfigCode::DebugWindowTopMost,
    ConfigCode::DebugWindowWidth,
    ConfigCode::DebugWindowHeight,
    ConfigCode::DebugSetWindowPos,
    ConfigCode::DebugWindowPosX,
    ConfigCode::DebugWindowPosY,
    ConfigCode::MoneyLabel,
    ConfigCode::MoneyFirst,
    ConfigCode::LoadLabel,
    ConfigCode::MaxShopItem,
    ConfigCode::DrawLineString,
    ConfigCode::BarChar1,
    ConfigCode::BarChar2,
    ConfigCode::TitleMenuString0,
    ConfigCode::TitleMenuString1,
    ConfigCode::ComAbleDefault,
    ConfigCode::StainDefault,
    ConfigCode::TimeupLabel,
    ConfigCode::ExpLvDef,
    ConfigCode::PalamLvDef,
    ConfigCode::PbandDef,
    ConfigCode::RelationDef,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebugConfig {
    pub debug_show_window: bool,
    pub debug_window_top_most: bool,
    pub debug_window_width: i32,
    pub debug_window_height: i32,
    pub debug_set_window_pos: bool,
    pub debug_window_pos_x: i32,
    pub debug_window_pos_y: i32,
}

impl Default for DebugConfig {
    fn default() -> Self {
        Self {
            debug_show_window: true,
            debug_window_top_most: true,
            debug_window_width: 400,
            debug_window_height: 300,
            debug_set_window_pos: false,
            debug_window_pos_x: 0,
            debug_window_pos_y: 0,
        }
    }
}

/// ゲームのデータフォルダ (csv / erb / resources / sav などの基準) を返す。
/// Emuera.NET は実行ファイルの隣に `Data/erb` があれば `Data` をデータフォルダとして使う
/// (SinEraTenseiP など)。`dir` 自体が `Data` を指している場合や通常の配置ではそのまま返す。
pub fn resolve_game_dir(dir: &Path) -> PathBuf {
    let data = ci_join(dir, "Data");
    if ci_join(&data, "erb").is_dir() {
        return data;
    }
    dir.to_path_buf()
}

/// `dir.join(name)`, but if that path does not exist, an entry of `dir` whose
/// name matches `name` ignoring ASCII case. Emuera runs on Windows, where file
/// names are case-insensitive, so games mix `CSV`/`csv`, `GameBase.csv`/`GAMEBASE.CSV`;
/// on case-sensitive file systems (Linux) the exact name would not be found.
pub fn ci_join(dir: &Path, name: &str) -> PathBuf {
    #[cfg(windows)]
    {
        // Windows filesystems are case-insensitive; skip `exists()`/`read_dir()` probes on misses.
        dir.join(name)
    }
    #[cfg(not(windows))]
    {
        let direct = dir.join(name);
        if direct.exists() {
            return direct;
        }
        std::fs::read_dir(dir)
            .ok()
            .and_then(|entries| {
                entries.flatten().find(|entry| entry.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            })
            .map_or(direct, |entry| entry.path())
    }
}

/// `base.join(rel)` with each component resolved by [`ci_join`], so a script's
/// `csv\\Chara0.csv` finds `CSV/CHARA0.CSV` on a case-sensitive file system.
pub fn ci_path(base: &Path, rel: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let mut out = PathBuf::with_capacity(base.as_os_str().len() + 1 + rel.as_os_str().len());
        out.push(base);
        for c in rel.components() {
            match c {
                std::path::Component::Normal(name) => out.push(name),
                std::path::Component::CurDir => {}
                other => out.push(other.as_os_str()),
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        // When a path of plain names exists as written, so does each of its prefixes, and every
        // component would resolve to itself: one existence check instead of one per component.
        if rel.components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
            // Callers keep the result (every resource image's path): size it once, not by doubling.
            let mut direct = PathBuf::with_capacity(base.as_os_str().len() + 1 + rel.as_os_str().len());
            direct.push(base);
            direct.extend(rel.components().filter(|c| matches!(c, std::path::Component::Normal(_))));
            if direct.exists() {
                return direct;
            }
        }
        let mut out = base.to_path_buf();
        let mut parent_exists = true;
        for c in rel.components() {
            match c {
                std::path::Component::Normal(name) => match name.to_str() {
                    Some(name) if parent_exists => {
                        out = ci_join(&out, name);
                        if !out.exists() {
                            parent_exists = false;
                        }
                    }
                    _ => out.push(name),
                },
                std::path::Component::CurDir => {}
                other => out.push(other.as_os_str()),
            }
        }
        out
    }
}

fn find_ci_file(dir: &Path, target: &str) -> Option<PathBuf> {
    let direct = dir.join(target);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.eq_ignore_ascii_case(target))
            && path.is_file()
        {
            return Some(path);
        }
    }
    None
}

fn has_unicode_bom(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        || bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00])
        || bytes.starts_with(&[0x00, 0x00, 0xFE, 0xFF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF])
}

fn count_recognized_keys(text: &str, allow_comma: bool) -> usize {
    split_era_lines(text)
        .into_iter()
        .filter(|line| !line.is_empty() && !line.starts_with(';'))
        .filter(|line| {
            let sep = if allow_comma {
                line.find([',', ':'])
            } else {
                line.find(':')
            };
            sep.and_then(|pos| ConfigCode::from_key(line[..pos].trim()))
                .is_some()
        })
        .count()
}

/// Encodes a config-style text file (`emuera.config`, `debug.config`, `macro.txt`). Japanese keeps the
/// Shift_JIS bytes Emuera writes; other languages use UTF-8 with a BOM so the Japanese keys survive a
/// round trip instead of being replaced by `?` in EUC-KR/GBK/Big5 (the BOM is honoured by both loaders).
pub(crate) fn encode_config_str(text: &str, lang: UseLanguage) -> Vec<u8> {
    if lang == UseLanguage::Japanese {
        encode_era_str(text, false, lang)
    } else {
        let mut bytes = Vec::with_capacity(3 + text.len());
        bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }
}

fn decode_config_bytes(bytes: &[u8], default_lang: UseLanguage, allow_comma: bool) -> String {
    if has_unicode_bom(bytes) {
        return decode_era_bytes(bytes, default_lang);
    }
    let default_decoded = decode_era_bytes(bytes, default_lang);
    if bytes.iter().any(|&b| b >= 0x80)
        && let Ok(utf8_str) = std::str::from_utf8(bytes)
        && count_recognized_keys(utf8_str, allow_comma)
            > count_recognized_keys(&default_decoded, allow_comma)
    {
        return utf8_str.to_owned();
    }
    default_decoded
}

impl DebugConfig {
    pub fn load_from_file(
        path: &Path,
        lang: UseLanguage,
        diag: &mut DiagnosticSink,
    ) -> Result<Self, EmueraError> {
        let mut cfg = Self::default();
        if !path.exists() {
            return Ok(cfg);
        }
        let bytes = std::fs::read(path)?;
        let text = decode_config_bytes(&bytes, lang, false);
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("debug.config")
            .to_string();

        for (idx, line) in split_era_lines(&text).into_iter().enumerate() {
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let pos = ScriptPosition::new(filename.clone(), (idx + 1) as i32);
            let tokens: Vec<&str> = line.split(':').collect();
            if tokens.len() < 2 {
                continue;
            }
            let Some(code) = ConfigCode::from_key(tokens[0].trim()) else {
                continue;
            };
            if let Err(err) = cfg.apply_value(code, tokens[1]) {
                diag.warn(err.to_string(), Some(pos), WarningLevel::Warn);
            }
        }
        Ok(cfg)
    }

    fn apply_value(&mut self, code: ConfigCode, raw: &str) -> Result<(), EmueraError> {
        let s = raw.trim();
        if s.is_empty() {
            return Ok(());
        }
        match code {
            ConfigCode::DebugShowWindow => self.debug_show_window = parse_bool(s)?,
            ConfigCode::DebugWindowTopMost => self.debug_window_top_most = parse_bool(s)?,
            ConfigCode::DebugWindowWidth => self.debug_window_width = parse_i32(s)?,
            ConfigCode::DebugWindowHeight => self.debug_window_height = parse_i32(s)?,
            ConfigCode::DebugSetWindowPos => self.debug_set_window_pos = parse_bool(s)?,
            ConfigCode::DebugWindowPosX => self.debug_window_pos_x = parse_i32(s)?,
            ConfigCode::DebugWindowPosY => self.debug_window_pos_y = parse_i32(s)?,
            _ => {}
        }
        Ok(())
    }

    pub fn save_to_file(&self, path: &Path, lang: UseLanguage) -> Result<(), EmueraError> {
        let mut out = String::new();
        for &code in DEBUG_CONFIG_ORDER {
            let val = match code {
                ConfigCode::DebugShowWindow => bool_to_str(self.debug_show_window).to_string(),
                ConfigCode::DebugWindowTopMost => {
                    bool_to_str(self.debug_window_top_most).to_string()
                }
                ConfigCode::DebugWindowWidth => self.debug_window_width.to_string(),
                ConfigCode::DebugWindowHeight => self.debug_window_height.to_string(),
                ConfigCode::DebugSetWindowPos => bool_to_str(self.debug_set_window_pos).to_string(),
                ConfigCode::DebugWindowPosX => self.debug_window_pos_x.to_string(),
                ConfigCode::DebugWindowPosY => self.debug_window_pos_y.to_string(),
                _ => continue,
            };
            out.push_str(code.japanese_text());
            out.push(':');
            out.push_str(&val);
            out.push_str("\r\n");
        }
        std::fs::write(path, encode_config_str(&out, lang))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplaceConfig {
    pub money_label: String,
    pub money_first: bool,
    pub load_label: String,
    pub max_shop_item: i32,
    pub draw_line_string: String,
    pub bar_char1: char,
    pub bar_char2: char,
    pub title_menu_string0: String,
    pub title_menu_string1: String,
    pub com_able_default: i32,
    pub stain_default: Vec<i64>,
    pub timeup_label: String,
    pub exp_lv_def: Vec<i64>,
    pub palam_lv_def: Vec<i64>,
    pub pband_def: i64,
    pub relation_def: i64,
}

impl Default for ReplaceConfig {
    fn default() -> Self {
        Self {
            money_label: "$".to_string(),
            money_first: true,
            load_label: "Now Loading...".to_string(),
            max_shop_item: 100,
            draw_line_string: "-".to_string(),
            bar_char1: '*',
            bar_char2: '.',
            title_menu_string0: "最初からはじめる".to_string(),
            title_menu_string1: "ロードしてはじめる".to_string(),
            com_able_default: 1,
            stain_default: vec![0, 0, 2, 1, 8],
            timeup_label: "時間切れ".to_string(),
            exp_lv_def: vec![0, 1, 4, 20, 50, 200],
            palam_lv_def: vec![
                0, 100, 500, 3000, 10000, 30000, 60000, 100000, 150000, 250000,
            ],
            pband_def: 4,
            relation_def: 0,
        }
    }
}

impl ReplaceConfig {
    pub fn load_from_file(
        &mut self,
        path: &Path,
        lang: UseLanguage,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        if !path.exists() {
            return Ok(());
        }
        let bytes = std::fs::read(path)?;
        let text = decode_config_bytes(&bytes, lang, true);
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("_Replace.csv")
            .to_string();

        for (idx, line) in split_era_lines(&text).into_iter().enumerate() {
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let pos = ScriptPosition::new(filename.clone(), (idx + 1) as i32);
            let Some(sep_pos) = line.find([',', ':']) else {
                continue;
            };
            let item_name = line[..sep_pos].trim();
            let raw_val = &line[sep_pos + 1..];
            if raw_val.trim().is_empty() {
                continue;
            }
            let Some(code) = ConfigCode::from_key(item_name) else {
                continue;
            };
            if let Err(err) = self.apply_value(code, raw_val) {
                diag.warn(err.to_string(), Some(pos), WarningLevel::Warn);
            }
        }
        if self.draw_line_string.is_empty() {
            self.draw_line_string = "-".to_string();
        }
        Ok(())
    }

    fn apply_value(&mut self, code: ConfigCode, raw: &str) -> Result<(), EmueraError> {
        let s = raw.trim();
        if s.is_empty() {
            return Ok(());
        }
        match code {
            ConfigCode::MoneyLabel => self.money_label = s.to_string(),
            ConfigCode::MoneyFirst => self.money_first = parse_bool(s)?,
            ConfigCode::LoadLabel => self.load_label = s.to_string(),
            ConfigCode::MaxShopItem => self.max_shop_item = parse_i32(s)?,
            ConfigCode::DrawLineString => {
                self.draw_line_string = if s.is_empty() {
                    "-".to_string()
                } else {
                    s.to_string()
                };
            }
            ConfigCode::BarChar1 => self.bar_char1 = parse_single_char(s)?,
            ConfigCode::BarChar2 => self.bar_char2 = parse_single_char(s)?,
            ConfigCode::TitleMenuString0 => self.title_menu_string0 = s.to_string(),
            ConfigCode::TitleMenuString1 => self.title_menu_string1 = s.to_string(),
            ConfigCode::ComAbleDefault => self.com_able_default = parse_i32(s)?,
            ConfigCode::StainDefault => self.stain_default = parse_i64_slash_list(s)?,
            ConfigCode::TimeupLabel => self.timeup_label = s.to_string(),
            ConfigCode::ExpLvDef => self.exp_lv_def = parse_i64_slash_list(s)?,
            ConfigCode::PalamLvDef => self.palam_lv_def = parse_i64_slash_list(s)?,
            ConfigCode::PbandDef => self.pband_def = parse_i64(s)?,
            ConfigCode::RelationDef => self.relation_def = parse_i64(s)?,
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub ignore_case: bool,
    pub use_rename_file: bool,
    pub use_replace_file: bool,
    pub use_mouse: bool,
    pub use_menu: bool,
    pub use_debug_command: bool,
    pub allow_multiple_instances: bool,
    pub auto_save: bool,
    pub use_key_macro: bool,
    pub sizable_window: bool,
    pub text_drawing_mode: TextDrawingMode,
    pub window_x: i32,
    pub window_y: i32,
    pub window_pos_x: i32,
    pub window_pos_y: i32,
    pub set_window_pos: bool,
    pub window_maximized: bool,
    pub max_log: i32,
    pub print_c_per_line: i32,
    pub print_c_length: i32,
    pub font_name: String,
    pub font_size: i32,
    pub line_height: i32,
    pub fore_color: RgbColor,
    pub back_color: RgbColor,
    pub focus_color: RgbColor,
    pub log_color: RgbColor,
    pub fps: i32,
    pub skip_frame: i32,
    pub scroll_height: i32,
    pub infinite_loop_alert_time: i32,
    pub display_warning_level: i32,
    pub display_report: bool,
    pub reduce_argument_on_load: ReduceArgumentOnLoadFlag,
    pub ignore_uncalled_function: bool,
    pub function_not_found_warning: DisplayWarningFlag,
    pub function_not_called_warning: DisplayWarningFlag,
    pub change_master_name_if_debug: bool,
    pub button_wrap: bool,
    pub search_subdirectory: bool,
    pub sort_with_filename: bool,
    pub last_key: i64,
    pub save_data_nos: i32,
    pub warn_back_compatibility: bool,
    pub allow_function_overloading: bool,
    pub warn_function_overloading: bool,
    pub text_editor: String,
    pub editor_type: TextEditorType,
    pub editor_argument: String,
    pub forbid_update_check: bool,
    pub use_erd: bool,
    pub varsize_dim_config: bool,
    pub check_duplicate_identifier: bool,
    pub replace_continuation_br: String,
    pub valid_extension: String,
    pub zip_save_data: bool,
    pub warn_normal_function_overloading: bool,
    pub compati_error_line: bool,
    pub compati_callname: bool,
    pub use_save_folder: bool,
    pub compati_rand: bool,
    pub compati_function_noignore_case: bool,
    pub system_allow_full_space: bool,
    pub system_save_in_utf8: bool,
    pub compati_linefeed_as_1739: bool,
    pub use_language: UseLanguage,
    pub allow_long_input_by_mouse: bool,
    pub compati_call_event: bool,
    pub compati_sp_chara: bool,
    pub system_save_in_binary: bool,
    pub compati_func_arg_optional: bool,
    pub compati_func_arg_auto_convert: bool,
    pub system_ignore_triple_symbol: bool,
    pub times_not_rigorous_calculation: bool,
    pub system_no_target: bool,
    pub system_ignore_string_set: bool,

    // Derived runtime flags (replacing static properties on Config)
    pub ic_function: bool,
    pub ic_variable: bool,
    pub drawing_param_shape_position_shift: i32,
    pub drawable_width: i32,
    /// VVII 版 Emuera.NET 向けのゲーム (setting.json の独自キーまたは Data/ 配置)。
    /// HTML_PRINT をその実装 (AngleSharp ベース) の挙動に合わせる。
    #[serde(default)]
    pub emuera_net_vvii: bool,
    /// setting.json の UseScopedVariableInstruction: Emuera.NET の VARI / VARS 命令を使う (既定 false)。
    /// 無効のときは VARI / VARS は普通の名前 (変数名・代入文) として扱う。
    #[serde(default)]
    pub use_scoped_variable_instruction: bool,

    // Fixed item set from _fixed.config
    pub fixed_items: HashSet<ConfigCode>,
}

impl Default for Config {
    fn default() -> Self {
        let mut cfg = Self {
            ignore_case: true,
            use_rename_file: false,
            use_replace_file: true,
            use_mouse: true,
            use_menu: true,
            use_debug_command: false,
            allow_multiple_instances: true,
            auto_save: true,
            use_key_macro: true,
            sizable_window: true,
            text_drawing_mode: TextDrawingMode::TextRenderer,
            window_x: 760,
            window_y: 480,
            window_pos_x: 0,
            window_pos_y: 0,
            set_window_pos: false,
            window_maximized: false,
            max_log: 5000,
            print_c_per_line: 3,
            print_c_length: 25,
            font_name: "ＭＳ ゴシック".to_string(),
            font_size: 18,
            line_height: 19,
            fore_color: RgbColor::new(192, 192, 192),
            back_color: RgbColor::new(0, 0, 0),
            focus_color: RgbColor::new(255, 255, 0),
            log_color: RgbColor::new(192, 192, 192),
            fps: 5,
            skip_frame: 3,
            scroll_height: 1,
            infinite_loop_alert_time: 5000,
            display_warning_level: 1,
            display_report: false,
            reduce_argument_on_load: ReduceArgumentOnLoadFlag::No,
            ignore_uncalled_function: true,
            function_not_found_warning: DisplayWarningFlag::Ignore,
            function_not_called_warning: DisplayWarningFlag::Ignore,
            change_master_name_if_debug: true,
            button_wrap: false,
            search_subdirectory: false,
            sort_with_filename: false,
            last_key: 0,
            save_data_nos: 20,
            warn_back_compatibility: true,
            allow_function_overloading: true,
            warn_function_overloading: true,
            text_editor: "notepad".to_string(),
            editor_type: TextEditorType::UserSetting,
            editor_argument: String::new(),
            forbid_update_check: false,
            use_erd: true,
            varsize_dim_config: false,
            check_duplicate_identifier: false,
            replace_continuation_br: " ".to_string(),
            valid_extension: "txt".to_string(),
            zip_save_data: false,
            warn_normal_function_overloading: false,
            compati_error_line: false,
            compati_callname: false,
            use_save_folder: false,
            compati_rand: false,
            compati_function_noignore_case: false,
            system_allow_full_space: true,
            system_save_in_utf8: false,
            compati_linefeed_as_1739: false,
            use_language: UseLanguage::Japanese,
            allow_long_input_by_mouse: false,
            compati_call_event: false,
            compati_sp_chara: false,
            system_save_in_binary: false,
            compati_func_arg_optional: false,
            compati_func_arg_auto_convert: false,
            system_ignore_triple_symbol: false,
            times_not_rigorous_calculation: false,
            system_no_target: false,
            system_ignore_string_set: false,
            ic_function: true,
            ic_variable: true,
            drawing_param_shape_position_shift: 3,
            drawable_width: 757,
            emuera_net_vvii: false,
            use_scoped_variable_instruction: false,
            fixed_items: HashSet::new(),
        };
        cfg.recompute_derived(false, None);
        cfg
    }
}

impl Config {
    /// Load configuration from `<exe_dir>` and `<csv_dir>`.
    /// Order: `_default.config` (or `default.config`) -> `emuera.config` -> `_fixed.config` (or `fixed.config`).
    pub fn load_from_dir(
        exe_dir: &Path,
        csv_dir: &Path,
        analysis_mode: bool,
        diag: &mut DiagnosticSink,
    ) -> Result<Self, EmueraError> {
        let mut cfg = Self::default();
        cfg.load_into(exe_dir, csv_dir, analysis_mode, diag)?;
        Ok(cfg)
    }

    /// Reload configuration cleanly (clears `fixed_items` first — private mod v2.1 fix).
    pub fn reload_from_dir(
        &mut self,
        exe_dir: &Path,
        csv_dir: &Path,
        analysis_mode: bool,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        *self = Self::default();
        self.load_into(exe_dir, csv_dir, analysis_mode, diag)
    }

    fn load_into(
        &mut self,
        exe_dir: &Path,
        csv_dir: &Path,
        analysis_mode: bool,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        let default_path = find_ci_file(csv_dir, "_default.config")
            .or_else(|| find_ci_file(csv_dir, "default.config"))
            .or_else(|| find_ci_file(exe_dir, "_default.config"))
            .or_else(|| find_ci_file(exe_dir, "default.config"));
        let fixed_path = find_ci_file(csv_dir, "_fixed.config")
            .or_else(|| find_ci_file(csv_dir, "fixed.config"));
        let user_config_path = find_ci_file(exe_dir, "emuera.config");

        if let Some(path) = default_path {
            self.load_file(&path, false, analysis_mode, diag)?;
        }
        if let Some(path) = user_config_path {
            self.load_file(&path, false, analysis_mode, diag)?;
        }
        if let Some(path) = fixed_path {
            self.load_file(&path, true, analysis_mode, diag)?;
        }

        // Private mod v4 fix: force MaxLog = 10000 in analysis mode regardless of config file.
        if analysis_mode {
            self.max_log = 10000;
        }
        self.recompute_derived(analysis_mode, Some(diag));
        Ok(())
    }

    fn load_file(
        &mut self,
        path: &Path,
        fix: bool,
        analysis_mode: bool,
        diag: &mut DiagnosticSink,
    ) -> Result<(), EmueraError> {
        if !path.exists() {
            return Ok(());
        }
        let bytes = std::fs::read(path)?;
        let text = decode_config_bytes(&bytes, self.use_language, false);
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("config")
            .to_string();

        for (idx, line) in split_era_lines(&text).into_iter().enumerate() {
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let pos = ScriptPosition::new(filename.clone(), (idx + 1) as i32);
            let tokens: Vec<&str> = line.split(':').collect();
            if tokens.len() < 2 {
                continue;
            }
            let Some(mut code) = ConfigCode::from_key(tokens[0].trim()) else {
                continue;
            };
            if code == ConfigCode::CompatiDRAWLINE {
                code = ConfigCode::CompatiLinefeedAs1739;
            }
            if self.fixed_items.contains(&code) {
                continue;
            }

            if code == ConfigCode::EditorArgument {
                self.editor_argument = tokens[1].to_string();
                if fix {
                    self.fixed_items.insert(code);
                }
                continue;
            }

            if code == ConfigCode::ReplaceContinuationBR {
                let raw_part = tokens[1..].join(":");
                let trimmed = raw_part.trim();
                self.replace_continuation_br =
                    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
                        trimmed[1..trimmed.len() - 1].to_string()
                    } else {
                        raw_part
                    };
                if fix {
                    self.fixed_items.insert(code);
                }
                continue;
            }

            let mut val_owned = tokens[1].to_string();
            if code == ConfigCode::TextEditor && tokens.len() > 2 {
                if tokens[2].starts_with('\\') {
                    val_owned.push(':');
                    val_owned.push_str(tokens[2]);
                }
                for extra in &tokens[3..] {
                    val_owned.push(':');
                    val_owned.push_str(extra);
                }
            }
            if code == ConfigCode::MaxLog && analysis_mode {
                val_owned = "10000".to_string();
            }

            match self.try_apply_main_value(code, &val_owned) {
                Ok(true) => {
                    if fix {
                        self.fixed_items.insert(code);
                    }
                }
                Ok(false) => {}
                Err(err) => {
                    diag.warn(err.to_string(), Some(pos), WarningLevel::Warn);
                }
            }
        }
        Ok(())
    }

    pub fn recompute_derived(
        &mut self,
        analysis_mode: bool,
        mut diag: Option<&mut DiagnosticSink>,
    ) {
        self.ic_function = self.ignore_case && !self.compati_function_noignore_case;
        self.ic_variable = self.ignore_case;

        if !self.allow_function_overloading {
            self.warn_function_overloading = true;
        }

        if self.font_size < 8 {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "フォントサイズが小さすぎます(8が下限)",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.font_size = 8;
        }
        if self.line_height < self.font_size {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "行の高さがフォントサイズより小さいため、フォントサイズと同じ高さと解釈されます",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.line_height = self.font_size;
        }
        if self.save_data_nos < 20 {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "表示するセーブデータ数が少なすぎます(20が下限)",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.save_data_nos = 20;
        }
        if self.save_data_nos > 80 {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "表示するセーブデータ数が多すぎます(80が上限)",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.save_data_nos = 80;
        }
        if self.max_log < 500 {
            if let Some(d) = diag.as_mut() {
                d.warn(
                    "ログ表示行数が少なすぎます(500が下限)",
                    None,
                    WarningLevel::Warn,
                );
            }
            self.max_log = 500;
        }
        if analysis_mode {
            self.max_log = 10000;
        }

        self.drawing_param_shape_position_shift = if self.text_drawing_mode != TextDrawingMode::WinApi
        {
            2.max(self.font_size / 6)
        } else {
            0
        };
        self.drawable_width = self.window_x.saturating_sub(self.drawing_param_shape_position_shift);
    }

    fn try_apply_main_value(
        &mut self,
        code: ConfigCode,
        raw: &str,
    ) -> Result<bool, EmueraError> {
        let s = raw.trim();
        if s.is_empty() {
            return Ok(false);
        }
        match code {
            ConfigCode::IgnoreCase => self.ignore_case = parse_bool(s)?,
            ConfigCode::UseRenameFile => self.use_rename_file = parse_bool(s)?,
            ConfigCode::UseReplaceFile => self.use_replace_file = parse_bool(s)?,
            ConfigCode::UseMouse => self.use_mouse = parse_bool(s)?,
            ConfigCode::UseMenu => self.use_menu = parse_bool(s)?,
            ConfigCode::UseDebugCommand => self.use_debug_command = parse_bool(s)?,
            ConfigCode::AllowMultipleInstances => self.allow_multiple_instances = parse_bool(s)?,
            ConfigCode::AutoSave => self.auto_save = parse_bool(s)?,
            ConfigCode::UseKeyMacro => self.use_key_macro = parse_bool(s)?,
            ConfigCode::SizableWindow => self.sizable_window = parse_bool(s)?,
            ConfigCode::TextDrawingMode => {
                self.text_drawing_mode = match s.to_ascii_uppercase().as_str() {
                    "GRAPHICS" => TextDrawingMode::Graphics,
                    "TEXTRENDERER" => TextDrawingMode::TextRenderer,
                    "WINAPI" => TextDrawingMode::WinApi,
                    _ => return Err(EmueraError::code("不正な指定です")),
                };
            }
            ConfigCode::WindowX => self.window_x = parse_i32(s)?,
            ConfigCode::WindowY => self.window_y = parse_i32(s)?,
            ConfigCode::WindowPosX => self.window_pos_x = parse_i32(s)?,
            ConfigCode::WindowPosY => self.window_pos_y = parse_i32(s)?,
            ConfigCode::SetWindowPos => self.set_window_pos = parse_bool(s)?,
            ConfigCode::WindowMaximixed => self.window_maximized = parse_bool(s)?,
            ConfigCode::MaxLog => self.max_log = parse_i32(s)?,
            ConfigCode::PrintCPerLine => self.print_c_per_line = parse_i32(s)?,
            ConfigCode::PrintCLength => self.print_c_length = parse_i32(s)?,
            ConfigCode::FontName => self.font_name = s.to_string(),
            ConfigCode::FontSize => self.font_size = parse_i32(s)?,
            ConfigCode::LineHeight => self.line_height = parse_i32(s)?,
            ConfigCode::ForeColor => self.fore_color = parse_color(s)?,
            ConfigCode::BackColor => self.back_color = parse_color(s)?,
            ConfigCode::FocusColor => self.focus_color = parse_color(s)?,
            ConfigCode::LogColor => self.log_color = parse_color(s)?,
            ConfigCode::FPS => self.fps = parse_i32(s)?,
            ConfigCode::SkipFrame => self.skip_frame = parse_i32(s)?,
            ConfigCode::ScrollHeight => self.scroll_height = parse_i32(s)?,
            ConfigCode::InfiniteLoopAlertTime => self.infinite_loop_alert_time = parse_i32(s)?,
            ConfigCode::DisplayWarningLevel => self.display_warning_level = parse_i32(s)?,
            ConfigCode::DisplayReport => self.display_report = parse_bool(s)?,
            ConfigCode::ReduceArgumentOnLoad => {
                self.reduce_argument_on_load = match s.to_ascii_uppercase().as_str() {
                    "YES" => ReduceArgumentOnLoadFlag::Yes,
                    "ONCE" => ReduceArgumentOnLoadFlag::Once,
                    "NO" => ReduceArgumentOnLoadFlag::No,
                    _ => return Err(EmueraError::code("不正な指定です")),
                };
            }
            ConfigCode::IgnoreUncalledFunction => self.ignore_uncalled_function = parse_bool(s)?,
            ConfigCode::FunctionNotFoundWarning => {
                self.function_not_found_warning = parse_warning_flag(s)?
            }
            ConfigCode::FunctionNotCalledWarning => {
                self.function_not_called_warning = parse_warning_flag(s)?
            }
            ConfigCode::ChangeMasterNameIfDebug => {
                self.change_master_name_if_debug = parse_bool(s)?
            }
            ConfigCode::ButtonWrap => self.button_wrap = parse_bool(s)?,
            ConfigCode::SearchSubdirectory => self.search_subdirectory = parse_bool(s)?,
            ConfigCode::SortWithFilename => self.sort_with_filename = parse_bool(s)?,
            ConfigCode::LastKey => self.last_key = parse_i64(s)?,
            ConfigCode::SaveDataNos => self.save_data_nos = parse_i32(s)?,
            ConfigCode::WarnBackCompatibility => self.warn_back_compatibility = parse_bool(s)?,
            ConfigCode::AllowFunctionOverloading => {
                self.allow_function_overloading = parse_bool(s)?
            }
            ConfigCode::WarnFunctionOverloading => self.warn_function_overloading = parse_bool(s)?,
            ConfigCode::TextEditor => self.text_editor = s.to_string(),
            ConfigCode::EditorType => {
                self.editor_type = match s.to_ascii_uppercase().as_str() {
                    "SAKURA" => TextEditorType::Sakura,
                    "TERAPAD" => TextEditorType::TeraPad,
                    "EMEDITOR" => TextEditorType::EmEditor,
                    "USER_SETTING" => TextEditorType::UserSetting,
                    _ => return Err(EmueraError::code("不正な指定です")),
                };
            }
            ConfigCode::EditorArgument => self.editor_argument = raw.to_string(),
            ConfigCode::ForbidUpdateCheck => self.forbid_update_check = parse_bool(s)?,
            ConfigCode::UseERD => self.use_erd = parse_bool(s)?,
            ConfigCode::VarsizeDimConfig => self.varsize_dim_config = parse_bool(s)?,
            ConfigCode::CheckDuplicateIdentifier => self.check_duplicate_identifier = parse_bool(s)?,
            ConfigCode::ValidExtension => self.valid_extension = s.to_string(),
            ConfigCode::ZipSaveData => self.zip_save_data = parse_bool(s)?,
            ConfigCode::WarnNormalFunctionOverloading => {
                self.warn_normal_function_overloading = parse_bool(s)?
            }
            ConfigCode::CompatiErrorLine => self.compati_error_line = parse_bool(s)?,
            ConfigCode::CompatiCALLNAME => self.compati_callname = parse_bool(s)?,
            ConfigCode::UseSaveFolder => self.use_save_folder = parse_bool(s)?,
            ConfigCode::CompatiRAND => self.compati_rand = parse_bool(s)?,
            ConfigCode::CompatiFunctionNoignoreCase => {
                self.compati_function_noignore_case = parse_bool(s)?
            }
            ConfigCode::SystemAllowFullSpace => self.system_allow_full_space = parse_bool(s)?,
            ConfigCode::SystemSaveInUTF8 => self.system_save_in_utf8 = parse_bool(s)?,
            ConfigCode::CompatiLinefeedAs1739 => self.compati_linefeed_as_1739 = parse_bool(s)?,
            ConfigCode::UseLanguage => {
                self.use_language = match s.to_ascii_uppercase().as_str() {
                    "JAPANESE" => UseLanguage::Japanese,
                    "KOREAN" => UseLanguage::Korean,
                    "CHINESE_HANS" => UseLanguage::ChineseHans,
                    "CHINESE_HANT" => UseLanguage::ChineseHant,
                    _ => return Err(EmueraError::code("不正な指定です")),
                };
            }
            ConfigCode::AllowLongInputByMouse => self.allow_long_input_by_mouse = parse_bool(s)?,
            ConfigCode::CompatiCallEvent => self.compati_call_event = parse_bool(s)?,
            ConfigCode::CompatiSPChara => self.compati_sp_chara = parse_bool(s)?,
            ConfigCode::SystemSaveInBinary => self.system_save_in_binary = parse_bool(s)?,
            ConfigCode::CompatiFuncArgOptional => self.compati_func_arg_optional = parse_bool(s)?,
            ConfigCode::CompatiFuncArgAutoConvert => {
                self.compati_func_arg_auto_convert = parse_bool(s)?
            }
            ConfigCode::SystemIgnoreTripleSymbol => {
                self.system_ignore_triple_symbol = parse_bool(s)?
            }
            ConfigCode::TimesNotRigorousCalculation => {
                self.times_not_rigorous_calculation = parse_bool(s)?
            }
            ConfigCode::SystemNoTarget => self.system_no_target = parse_bool(s)?,
            ConfigCode::SystemIgnoreStringSet => self.system_ignore_string_set = parse_bool(s)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), EmueraError> {
        let mut out = String::new();
        for &code in MAIN_CONFIG_ORDER {
            if code == ConfigCode::CompatiDRAWLINE {
                continue;
            }
            if code == ConfigCode::ChangeMasterNameIfDebug && self.change_master_name_if_debug {
                continue;
            }
            if code == ConfigCode::LastKey && self.last_key == 0 {
                continue;
            }
            let val = match code {
                ConfigCode::IgnoreCase => bool_to_str(self.ignore_case).to_string(),
                ConfigCode::UseRenameFile => bool_to_str(self.use_rename_file).to_string(),
                ConfigCode::UseReplaceFile => bool_to_str(self.use_replace_file).to_string(),
                ConfigCode::UseMouse => bool_to_str(self.use_mouse).to_string(),
                ConfigCode::UseMenu => bool_to_str(self.use_menu).to_string(),
                ConfigCode::UseDebugCommand => bool_to_str(self.use_debug_command).to_string(),
                ConfigCode::AllowMultipleInstances => {
                    bool_to_str(self.allow_multiple_instances).to_string()
                }
                ConfigCode::AutoSave => bool_to_str(self.auto_save).to_string(),
                ConfigCode::UseKeyMacro => bool_to_str(self.use_key_macro).to_string(),
                ConfigCode::SizableWindow => bool_to_str(self.sizable_window).to_string(),
                ConfigCode::TextDrawingMode => self.text_drawing_mode.to_string(),
                ConfigCode::WindowX => self.window_x.to_string(),
                ConfigCode::WindowY => self.window_y.to_string(),
                ConfigCode::WindowPosX => self.window_pos_x.to_string(),
                ConfigCode::WindowPosY => self.window_pos_y.to_string(),
                ConfigCode::SetWindowPos => bool_to_str(self.set_window_pos).to_string(),
                ConfigCode::WindowMaximixed => bool_to_str(self.window_maximized).to_string(),
                ConfigCode::MaxLog => self.max_log.to_string(),
                ConfigCode::PrintCPerLine => self.print_c_per_line.to_string(),
                ConfigCode::PrintCLength => self.print_c_length.to_string(),
                ConfigCode::FontName => self.font_name.clone(),
                ConfigCode::FontSize => self.font_size.to_string(),
                ConfigCode::LineHeight => self.line_height.to_string(),
                ConfigCode::ForeColor => self.fore_color.to_string(),
                ConfigCode::BackColor => self.back_color.to_string(),
                ConfigCode::FocusColor => self.focus_color.to_string(),
                ConfigCode::LogColor => self.log_color.to_string(),
                ConfigCode::FPS => self.fps.to_string(),
                ConfigCode::SkipFrame => self.skip_frame.to_string(),
                ConfigCode::ScrollHeight => self.scroll_height.to_string(),
                ConfigCode::InfiniteLoopAlertTime => self.infinite_loop_alert_time.to_string(),
                ConfigCode::DisplayWarningLevel => self.display_warning_level.to_string(),
                ConfigCode::DisplayReport => bool_to_str(self.display_report).to_string(),
                ConfigCode::ReduceArgumentOnLoad => self.reduce_argument_on_load.to_string(),
                ConfigCode::IgnoreUncalledFunction => {
                    bool_to_str(self.ignore_uncalled_function).to_string()
                }
                ConfigCode::FunctionNotFoundWarning => self.function_not_found_warning.to_string(),
                ConfigCode::FunctionNotCalledWarning => {
                    self.function_not_called_warning.to_string()
                }
                ConfigCode::ChangeMasterNameIfDebug => {
                    bool_to_str(self.change_master_name_if_debug).to_string()
                }
                ConfigCode::ButtonWrap => bool_to_str(self.button_wrap).to_string(),
                ConfigCode::SearchSubdirectory => bool_to_str(self.search_subdirectory).to_string(),
                ConfigCode::SortWithFilename => bool_to_str(self.sort_with_filename).to_string(),
                ConfigCode::LastKey => self.last_key.to_string(),
                ConfigCode::SaveDataNos => self.save_data_nos.to_string(),
                ConfigCode::WarnBackCompatibility => {
                    bool_to_str(self.warn_back_compatibility).to_string()
                }
                ConfigCode::AllowFunctionOverloading => {
                    bool_to_str(self.allow_function_overloading).to_string()
                }
                ConfigCode::WarnFunctionOverloading => {
                    bool_to_str(self.warn_function_overloading).to_string()
                }
                ConfigCode::TextEditor => self.text_editor.clone(),
                ConfigCode::EditorType => self.editor_type.to_string(),
                ConfigCode::EditorArgument => self.editor_argument.clone(),
                ConfigCode::ForbidUpdateCheck => bool_to_str(self.forbid_update_check).to_string(),
                ConfigCode::UseERD => bool_to_str(self.use_erd).to_string(),
                ConfigCode::VarsizeDimConfig => bool_to_str(self.varsize_dim_config).to_string(),
                ConfigCode::CheckDuplicateIdentifier => bool_to_str(self.check_duplicate_identifier).to_string(),
                ConfigCode::ReplaceContinuationBR => format!("\"{}\"", self.replace_continuation_br),
                ConfigCode::ValidExtension => self.valid_extension.clone(),
                ConfigCode::ZipSaveData => bool_to_str(self.zip_save_data).to_string(),
                ConfigCode::WarnNormalFunctionOverloading => {
                    bool_to_str(self.warn_normal_function_overloading).to_string()
                }
                ConfigCode::CompatiErrorLine => bool_to_str(self.compati_error_line).to_string(),
                ConfigCode::CompatiCALLNAME => bool_to_str(self.compati_callname).to_string(),
                ConfigCode::UseSaveFolder => bool_to_str(self.use_save_folder).to_string(),
                ConfigCode::CompatiRAND => bool_to_str(self.compati_rand).to_string(),
                ConfigCode::CompatiFunctionNoignoreCase => {
                    bool_to_str(self.compati_function_noignore_case).to_string()
                }
                ConfigCode::SystemAllowFullSpace => {
                    bool_to_str(self.system_allow_full_space).to_string()
                }
                ConfigCode::SystemSaveInUTF8 => bool_to_str(self.system_save_in_utf8).to_string(),
                ConfigCode::CompatiLinefeedAs1739 => {
                    bool_to_str(self.compati_linefeed_as_1739).to_string()
                }
                ConfigCode::UseLanguage => self.use_language.to_string(),
                ConfigCode::AllowLongInputByMouse => {
                    bool_to_str(self.allow_long_input_by_mouse).to_string()
                }
                ConfigCode::CompatiCallEvent => bool_to_str(self.compati_call_event).to_string(),
                ConfigCode::CompatiSPChara => bool_to_str(self.compati_sp_chara).to_string(),
                ConfigCode::SystemSaveInBinary => {
                    bool_to_str(self.system_save_in_binary).to_string()
                }
                ConfigCode::CompatiFuncArgOptional => {
                    bool_to_str(self.compati_func_arg_optional).to_string()
                }
                ConfigCode::CompatiFuncArgAutoConvert => {
                    bool_to_str(self.compati_func_arg_auto_convert).to_string()
                }
                ConfigCode::SystemIgnoreTripleSymbol => {
                    bool_to_str(self.system_ignore_triple_symbol).to_string()
                }
                ConfigCode::TimesNotRigorousCalculation => {
                    bool_to_str(self.times_not_rigorous_calculation).to_string()
                }
                ConfigCode::SystemNoTarget => bool_to_str(self.system_no_target).to_string(),
                ConfigCode::SystemIgnoreStringSet => {
                    bool_to_str(self.system_ignore_string_set).to_string()
                }
                _ => continue,
            };
            out.push_str(code.japanese_text());
            out.push(':');
            out.push_str(&val);
            out.push_str("\r\n");
        }
        std::fs::write(path, encode_config_str(&out, self.use_language))?;
        Ok(())
    }

    /// Returns normalized lowercase allowed extensions from `ValidExtension`.
    pub fn valid_extensions(&self) -> Vec<String> {
        self.valid_extension
            .split(',')
            .map(str::trim)
            .filter(|extension| !extension.is_empty())
            .map(str::to_ascii_lowercase)
            .collect()
    }

    /// Mirrors `ConfigData.GetConfigValueInERB` (`GETCONFIG` / `GETCONFIGS`).
    pub fn get_config_in_erb(
        &self,
        replace: &ReplaceConfig,
        key: &str,
    ) -> Result<ErbConfigValue, String> {
        let Some(code) = ConfigCode::from_key(key) else {
            return Err(format!("文字列\"{key}\"は適切なコンフィグ名ではありません"));
        };
        let val = match code {
            ConfigCode::AutoSave => ErbConfigValue::Int(i64::from(self.auto_save)),
            ConfigCode::ForbidUpdateCheck => ErbConfigValue::Int(i64::from(self.forbid_update_check)),
            ConfigCode::UseERD => ErbConfigValue::Int(i64::from(self.use_erd)),
            ConfigCode::VarsizeDimConfig => ErbConfigValue::Int(i64::from(self.varsize_dim_config)),
            ConfigCode::CheckDuplicateIdentifier => ErbConfigValue::Int(i64::from(self.check_duplicate_identifier)),
            ConfigCode::ReplaceContinuationBR => ErbConfigValue::Str(self.replace_continuation_br.clone()),
            ConfigCode::ValidExtension => ErbConfigValue::Str(self.valid_extension.clone()),
            ConfigCode::ZipSaveData => ErbConfigValue::Int(i64::from(self.zip_save_data)),
            ConfigCode::MoneyFirst => ErbConfigValue::Int(i64::from(replace.money_first)),
            ConfigCode::WindowX => ErbConfigValue::Int(self.window_x as i64),
            // EE v55 exposes the configured height, independent of CLIENTHEIGHT().
            ConfigCode::WindowY => ErbConfigValue::Int(self.window_y as i64),
            ConfigCode::PrintCPerLine => ErbConfigValue::Int(self.print_c_per_line as i64),
            ConfigCode::PrintCLength => ErbConfigValue::Int(self.print_c_length as i64),
            ConfigCode::FontSize => ErbConfigValue::Int(self.font_size as i64),
            ConfigCode::LineHeight => ErbConfigValue::Int(self.line_height as i64),
            ConfigCode::SaveDataNos => ErbConfigValue::Int(self.save_data_nos as i64),
            ConfigCode::MaxShopItem => ErbConfigValue::Int(replace.max_shop_item as i64),
            ConfigCode::ComAbleDefault => ErbConfigValue::Int(replace.com_able_default as i64),
            ConfigCode::ForeColor => ErbConfigValue::Int(self.fore_color.to_packed_i64()),
            ConfigCode::BackColor => ErbConfigValue::Int(self.back_color.to_packed_i64()),
            ConfigCode::FocusColor => ErbConfigValue::Int(self.focus_color.to_packed_i64()),
            ConfigCode::LogColor => ErbConfigValue::Int(self.log_color.to_packed_i64()),
            ConfigCode::PbandDef => ErbConfigValue::Int(replace.pband_def),
            ConfigCode::RelationDef => ErbConfigValue::Int(replace.relation_def),
            ConfigCode::FontName => ErbConfigValue::Str(self.font_name.clone()),
            ConfigCode::MoneyLabel => ErbConfigValue::Str(replace.money_label.clone()),
            ConfigCode::LoadLabel => ErbConfigValue::Str(replace.load_label.clone()),
            ConfigCode::DrawLineString => ErbConfigValue::Str(replace.draw_line_string.clone()),
            ConfigCode::TitleMenuString0 => ErbConfigValue::Str(replace.title_menu_string0.clone()),
            ConfigCode::TitleMenuString1 => ErbConfigValue::Str(replace.title_menu_string1.clone()),
            ConfigCode::TimeupLabel => ErbConfigValue::Str(replace.timeup_label.clone()),
            ConfigCode::BarChar1 => ErbConfigValue::Str(replace.bar_char1.to_string()),
            ConfigCode::BarChar2 => ErbConfigValue::Str(replace.bar_char2.to_string()),
            ConfigCode::TextDrawingMode => ErbConfigValue::Str(self.text_drawing_mode.to_string()),
            _ => {
                return Err(format!(
                    "コンフィグ文字列\"{key}\"の値の取得は許可されていません"
                ));
            }
        };
        Ok(val)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct SettingJson {
    pub use_button_focus_background_color: bool,
    pub use_new_random: bool,
    pub use_scoped_variable_instruction: bool,
    #[serde(rename = "UseRenameInCharaCSV")]
    pub use_rename_in_chara_csv: bool,
    /// VVII 版 Emuera.NET 独自のキー (EE の setting.json には無いもの) が書かれているか。
    #[serde(skip)]
    pub emuera_net_vvii: bool,
}

/// VVII 版 Emuera.NET だけが setting.json に書き出すキー。
const VVII_ONLY_SETTING_KEYS: &[&str] = &[
    "ImageSamplingOption",
    "CheckUTF8withBOM",
    "FontAntialias",
    "UseRenameInCharaCSV",
    "起動時に読み込まないERBフォルダ",
];

impl SettingJson {
    pub fn load_from_dir(exe_dir: &Path, diag: &mut DiagnosticSink) -> Self {
        let Some(path) = find_ci_file(exe_dir, "setting.json") else {
            return Self::default();
        };
        let result = std::fs::read_to_string(&path)
            .map_err(EmueraError::from)
            .and_then(|text| {
                let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text);
                let value: serde_json::Value =
                    serde_json::from_str(text).map_err(|err| EmueraError::code(err.to_string()))?;
                let vvii = value
                    .as_object()
                    .is_some_and(|obj| VVII_ONLY_SETTING_KEYS.iter().any(|key| obj.contains_key(*key)));
                let mut settings: Self =
                    serde_json::from_value(value).map_err(|err| EmueraError::code(err.to_string()))?;
                settings.emuera_net_vvii = vvii;
                Ok(settings)
            });
        match result {
            Ok(settings) => settings,
            Err(err) => {
                diag.warn(format!("{}: {err}", path.display()), None, WarningLevel::Warn);
                Self::default()
            }
        }
    }
}

fn bool_to_str(b: bool) -> &'static str {
    if b { "YES" } else { "NO" }
}

fn parse_bool(s: &str) -> Result<bool, EmueraError> {
    if let Ok(n) = s.parse::<i32>() {
        return Ok(n != 0);
    }
    let up = s.to_ascii_uppercase();
    match up.as_str() {
        "NO" | "FALSE" | "後" => Ok(false),
        "YES" | "TRUE" | "前" => Ok(true),
        _ => Err(EmueraError::code("不正な指定です")),
    }
}

fn parse_i32(s: &str) -> Result<i32, EmueraError> {
    s.parse::<i32>()
        .map_err(|_| EmueraError::code("数字でない文字が含まれています"))
}

fn parse_i64(s: &str) -> Result<i64, EmueraError> {
    s.parse::<i64>()
        .map_err(|_| EmueraError::code("数字でない文字が含まれています"))
}

fn parse_single_char(s: &str) -> Result<char, EmueraError> {
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(c),
        _ => Err(EmueraError::code("不正な指定です")),
    }
}

fn parse_color(s: &str) -> Result<RgbColor, EmueraError> {
    let tokens: Vec<&str> = s.split(',').collect();
    if tokens.len() < 3 {
        return Err(EmueraError::code("値をColor指定子として認識できません"));
    }
    let parse_u8 = |part: &str| -> Result<u8, EmueraError> {
        let v: i32 = part
            .trim()
            .parse()
            .map_err(|_| EmueraError::code("値をColor指定子として認識できません"))?;
        if !(0..=255).contains(&v) {
            return Err(EmueraError::code("値をColor指定子として認識できません"));
        }
        Ok(v as u8)
    };
    Ok(RgbColor::new(
        parse_u8(tokens[0])?,
        parse_u8(tokens[1])?,
        parse_u8(tokens[2])?,
    ))
}

fn parse_i64_slash_list(s: &str) -> Result<Vec<i64>, EmueraError> {
    s.split('/')
        .map(|part| parse_i64(part.trim()))
        .collect()
}

fn parse_warning_flag(s: &str) -> Result<DisplayWarningFlag, EmueraError> {
    match s.to_ascii_uppercase().as_str() {
        "IGNORE" => Ok(DisplayWarningFlag::Ignore),
        "LATER" => Ok(DisplayWarningFlag::Later),
        "ONCE" => Ok(DisplayWarningFlag::Once),
        "DISPLAY" => Ok(DisplayWarningFlag::Display),
        _ => Err(EmueraError::code("不正な指定です")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_path_resolves_existing_and_missing_paths_like_each_component() {
        let dir = make_temp_dir("ci_path");
        std::fs::create_dir_all(dir.join("Sub").join("Deep")).unwrap();
        std::fs::write(dir.join("Sub").join("Deep").join("File.TXT"), "x").unwrap();
        let by_component = |rel: &str| {
            let mut out = dir.clone();
            for c in Path::new(rel).components() {
                match c {
                    std::path::Component::Normal(name) => out = ci_join(&out, name.to_str().unwrap()),
                    std::path::Component::CurDir => {}
                    other => out.push(other.as_os_str()),
                }
            }
            out
        };
        for rel in ["Sub/Deep/File.TXT", "./Sub/./Deep/File.TXT", "Sub/Deep", "Sub/Missing/File.TXT", "Sub/Deep/none.txt", "sub/deep/file.txt", ""] {
            assert_eq!(ci_path(&dir, Path::new(rel)), by_component(rel), "{rel}");
        }
        assert_eq!(ci_path(&dir, Path::new("./Sub/Deep/File.TXT")), dir.join("Sub").join("Deep").join("File.TXT"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn emee_config_values_round_trip() {
        let dir = make_temp_dir("emee");
        let path = dir.join("emuera.config");
        let mut diag = DiagnosticSink::new(0, false);
        let replace = ReplaceConfig::default();
        let defaults = Config::default();
        let values = [
            ("forbidupdatecheck", 0),
            ("UseERD", 1),
            ("VarsizeDimConfig", 0),
            ("erdの識別子とローカル変数の重複を確認する", 0),
            ("ZipSaveData", 0),
        ];
        for (key, default) in values {
            assert_eq!(defaults.get_config_in_erb(&replace, key), Ok(ErbConfigValue::Int(default)));
        }
        assert_eq!(defaults.replace_continuation_br, " ");
        assert_eq!(defaults.valid_extension, "txt");

        for (raw, expected) in [(" \" \" ", " "), ("\"\"", ""), ("  a:b:  ", "  a:b:  ")] {
            let mut input = format!("ReplaceContinuationBR:{raw}\nvalidextension: TXT, , Csv\n");
            for (key, default) in values {
                input.push_str(&format!("{key}:{}\n", 1 - default));
            }
            input.push_str(concat!(
                "ERAMAKER互換性に関する警告を表示する:YES\n",
                "セーブデータをSAVフォルダ内に作成する:YES\n",
                "VER1739以前の非ボタン折り返しを再現する:YES\n",
                "TIMESの計算をERAMAKERにあわせる:YES\n",
                "RIKAICHAN未対応設定:INVALID\n",
                "EMUERAの表示言語:INVALID\n",
                "CONFIGファイルの内容を英語で保存する:INVALID\n",
            ));
            std::fs::write(&path, input).unwrap();
            let mut config = Config::default();
            config.load_file(&path, true, false, &mut diag).unwrap();
            assert!(config.fixed_items.contains(&ConfigCode::ReplaceContinuationBR));
            config.save_to_file(&path).unwrap();
            let mut reloaded = Config::default();
            reloaded.load_file(&path, false, false, &mut diag).unwrap();
            for cfg in [&config, &reloaded] {
                for (key, default) in values {
                    assert_eq!(cfg.get_config_in_erb(&replace, key), Ok(ErbConfigValue::Int(1 - default)));
                }
                assert_eq!(cfg.get_config_in_erb(&replace, "ReplaceContinuationBR"), Ok(ErbConfigValue::Str(expected.to_string())));
                assert_eq!(cfg.get_config_in_erb(&replace, "ValidExtension"), Ok(ErbConfigValue::Str("TXT, , Csv".to_string())));
                assert_eq!(cfg.valid_extensions(), ["txt", "csv"]);
            }
        }
        for key in [
            "ERAMAKER互換性に関する警告を表示する",
            "セーブデータをSAVフォルダ内に作成する",
            "VER1739以前の非ボタン折り返しを再現する",
            "TIMESの計算をERAMAKERにあわせる",
        ] {
            assert!(ConfigCode::from_key(key).is_some(), "{key}");
        }
        assert!(diag.warnings().is_empty(), "{:?}", diag.warnings());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn emee_reference_configuration_loads_without_warnings() {
        let dir = Path::new(r"E:\AI_temp\Emuera.NET 1824+v24+EMv18+EEv56+Rikaichan");
        let mut diag = DiagnosticSink::new(0, false);
        let path = dir.join("emuera.config");
        if path.exists() {
            Config::default().load_file(&path, false, false, &mut diag).unwrap();
        }
        if dir.join("setting.json").exists() {
            SettingJson::load_from_dir(dir, &mut diag);
        }
        assert!(diag.warnings().is_empty(), "{:?}", diag.warnings());
    }

    #[test]
    fn setting_json_handles_missing_bom_and_invalid_files() {
        let dir = make_temp_dir("setting_json");
        let mut diag = DiagnosticSink::new(0, false);
        assert_eq!(SettingJson::load_from_dir(&dir, &mut diag), SettingJson::default());
        let path = dir.join("SETTING.JSON");
        std::fs::write(&path, "\u{FEFF}{\"UseButtonFocusBackgroundColor\":true,\"UseNewRandom\":true}").unwrap();
        assert_eq!(SettingJson::load_from_dir(&dir, &mut diag), SettingJson {
            use_button_focus_background_color: true,
            use_new_random: true,
            use_scoped_variable_instruction: false,
            use_rename_in_chara_csv: false,
            emuera_net_vvii: false,
        });
        assert!(diag.warnings().is_empty());
        std::fs::write(&path, r#"{"UseNewRandom":true,"FontAntialias":1}"#).unwrap();
        assert!(SettingJson::load_from_dir(&dir, &mut diag).emuera_net_vvii);
        std::fs::write(&path, r#"{"UseRenameInCharaCSV":true}"#).unwrap();
        let rename_setting = SettingJson::load_from_dir(&dir, &mut diag);
        assert!(rename_setting.use_rename_in_chara_csv);
        assert!(rename_setting.emuera_net_vvii);
        std::fs::write(&path, "{]").unwrap();
        assert_eq!(SettingJson::load_from_dir(&dir, &mut diag), SettingJson::default());
        assert_eq!(diag.warnings().len(), 1);
        assert_eq!(diag.warnings()[0].level, WarningLevel::Warn);
        std::fs::remove_dir_all(dir).unwrap();
    }
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("emuera_cfg_test_{name}_{nanos}"));
        std::fs::create_dir_all(dir.join("csv")).unwrap();
        dir
    }

    #[test]
    fn non_japanese_config_saves_as_utf8_bom_and_round_trips_japanese_text() {
        let dir = make_temp_dir("korean_save");
        let path = dir.join("emuera.config");
        let mut diag = DiagnosticSink::new(0, false);
        for lang in [UseLanguage::Korean, UseLanguage::ChineseHans, UseLanguage::ChineseHant] {
            let mut config = Config {
                use_language: lang,
                ..Config::default()
            };
            // Half-width katakana is unmappable in EUC-KR / GBK / Big5 and used to become `?`.
            config.text_editor = "ﾒﾓ帳込み.exe".to_string();
            config.save_to_file(&path).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "{lang:?}");
            assert!(!bytes.contains(&b'?'), "{lang:?}");
            let mut reloaded = Config {
                use_language: lang,
                ..Config::default()
            };
            reloaded.load_file(&path, false, false, &mut diag).unwrap();
            assert_eq!(reloaded.text_editor, config.text_editor, "{lang:?}");
            assert_eq!(reloaded.use_language, lang);
        }
        // Japanese keeps writing Shift_JIS without a BOM, as Emuera does.
        Config::default().save_to_file(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(std::str::from_utf8(&bytes).is_err());
        assert!(diag.warnings().is_empty(), "{:?}", diag.warnings());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn config_precedence_and_fixed_reload() {
        let dir = make_temp_dir("precedence");
        let csv_dir = dir.join("csv");
        std::fs::write(
            csv_dir.join("_default.config"),
            encode_era_str(
                "ウィンドウ幅:900\r\nフォントサイズ:20\r\n一行の高さ:22\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("emuera.config"),
            encode_era_str(
                "ウィンドウ幅:1024\r\n表示するセーブデータ数:30\r\n関連づけるテキストエディタ:C:\\tools\\editor.exe\r\nエディタに渡す行指定引数: -n\r\nCompatiDRAWLINE:YES\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();
        std::fs::write(
            csv_dir.join("_fixed.config"),
            encode_era_str("ウィンドウ幅:800\r\n", false, UseLanguage::Japanese),
        )
        .unwrap();

        let mut diag = DiagnosticSink::new(1, false);
        let mut cfg = Config::load_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
        assert!(!diag.has_warnings());
        assert_eq!(cfg.window_x, 800);
        assert_eq!(cfg.font_size, 20);
        assert_eq!(cfg.save_data_nos, 30);
        assert_eq!(cfg.text_editor, "C:\\tools\\editor.exe");
        assert_eq!(cfg.editor_argument, " -n");
        assert!(cfg.compati_linefeed_as_1739);
        assert!(cfg.fixed_items.contains(&ConfigCode::WindowX));

        // Private mod v2.1: update _fixed.config to remove WindowX lock and reload
        std::fs::write(csv_dir.join("_fixed.config"), b"").unwrap();
        cfg.reload_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
        assert_eq!(cfg.window_x, 1024);
        assert!(!cfg.fixed_items.contains(&ConfigCode::WindowX));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn analysis_mode_forces_max_log_10000_and_clamps() {
        let dir = make_temp_dir("analysis");
        let csv_dir = dir.join("csv");
        std::fs::write(
            dir.join("emuera.config"),
            encode_era_str(
                "履歴ログの行数:2000\r\nフォントサイズ:4\r\n一行の高さ:2\r\n表示するセーブデータ数:99\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();

        let mut diag = DiagnosticSink::new(1, true);
        let cfg = Config::load_from_dir(&dir, &csv_dir, true, &mut diag).unwrap();
        assert_eq!(cfg.max_log, 10000);
        assert_eq!(cfg.font_size, 8);
        assert_eq!(cfg.line_height, 8);
        assert_eq!(cfg.save_data_nos, 80);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_and_get_config_in_erb() {
        let dir = make_temp_dir("replace");
        let rep_path = dir.join("csv").join("_Replace.csv");
        std::fs::write(
            &rep_path,
            encode_era_str(
                "お金の単位,円\r\n単位の位置,後\r\nEXPLVの初期値:0/10/50\r\n",
                false,
                UseLanguage::Japanese,
            ),
        )
        .unwrap();
        let mut diag = DiagnosticSink::new(1, false);
        let mut replace = ReplaceConfig::default();
        replace
            .load_from_file(&rep_path, UseLanguage::Japanese, &mut diag)
            .unwrap();
        assert_eq!(replace.money_label, "円");
        assert!(!replace.money_first);
        assert_eq!(replace.exp_lv_def, vec![0, 10, 50]);

        let cfg = Config::default();
        assert_eq!(
            cfg.get_config_in_erb(&replace, "文字色").unwrap(),
            ErbConfigValue::Int((192 * 256 + 192) * 256 + 192)
        );
        assert_eq!(
            cfg.get_config_in_erb(&replace, "お金の単位").unwrap(),
            ErbConfigValue::Str("円".to_string())
        );
        assert!(cfg.get_config_in_erb(&replace, "大文字小文字の違いを無視する").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_config_without_emuera_config_applies_window_and_utf8_no_bom() {
        let dir = make_temp_dir("default_only");
        let csv_dir = dir.join("csv");
        let raw_utf8 = concat!(
            "ウィンドウ幅:940\r\n",
            "ウィンドウ高さ:620\r\n",
            "フォントサイズ:17\r\n",
            "一行の高さ:17\r\n",
            "起動時のウィンドウ位置を指定する:YES\r\n",
            "ウィンドウ位置X:100\r\n",
            "ウィンドウ位置Y:50\r\n",
            "ウィンドウの高さを可変にする:NO\r\n",
        );
        std::fs::write(csv_dir.join("_default.config"), raw_utf8.as_bytes()).unwrap();

        let mut diag = DiagnosticSink::new(1, false);
        let cfg = Config::load_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
        assert!(!diag.has_warnings());
        assert_eq!(cfg.window_x, 940);
        assert_eq!(cfg.window_y, 620);
        for key in ["ウィンドウ高さ", "WindowY"] {
            assert_eq!(cfg.get_config_in_erb(&ReplaceConfig::default(), key), Ok(ErbConfigValue::Int(620)));
        }
        assert_eq!(cfg.font_size, 17);
        assert_eq!(cfg.line_height, 17);
        assert!(cfg.set_window_pos);
        assert_eq!(cfg.window_pos_x, 100);
        assert_eq!(cfg.window_pos_y, 50);
        assert!(!cfg.sizable_window);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_config_root_fallback_when_csv_missing() {
        let dir = make_temp_dir("default_fallback");
        let csv_dir = dir.join("csv");
        std::fs::write(dir.join("_default.config"), b"WindowX:910\r\nWindowY:510\r\n").unwrap();

        let mut diag = DiagnosticSink::new(1, false);
        let cfg = Config::load_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
        assert_eq!(cfg.window_x, 910);
        assert_eq!(cfg.window_y, 510);

        std::fs::write(csv_dir.join("_default.config"), b"WindowX:960\r\n").unwrap();
        let cfg2 = Config::load_from_dir(&dir, &csv_dir, false, &mut diag).unwrap();
        assert_eq!(cfg2.window_x, 960);
        assert_eq!(cfg2.window_y, 480);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
