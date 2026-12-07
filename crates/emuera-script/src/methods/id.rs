use serde::{Deserialize, Serialize};

/// Type tag for an Emuera expression or variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ValueType {
    Int,
    Str,
}

impl ValueType {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Int => "整数",
            Self::Str => "文字列",
        }
    }
}

/// Signature metadata for every built-in expression method (`Creator.cs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuiltinMethodMeta {
    pub id: BuiltinMethodId,
    pub name: &'static str,
    pub return_type: ValueType,
    pub can_restructure: bool,
    pub has_unique_restructure: bool,
}

macro_rules! define_builtin_methods {
    ($(($variant:ident, $name:literal, $ret:expr, $restruct:expr, $uniq:expr)),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum BuiltinMethodId {
            $($variant,)*
        }

        pub const BUILTIN_METHODS: &[BuiltinMethodMeta] = &[
            $(
                BuiltinMethodMeta {
                    id: BuiltinMethodId::$variant,
                    name: $name,
                    return_type: $ret,
                    can_restructure: $restruct,
                    has_unique_restructure: $uniq,
                },
            )*
        ];

        impl BuiltinMethodId {
            pub fn meta(self) -> &'static BuiltinMethodMeta {
                &BUILTIN_METHODS[self as usize]
            }

            pub fn canonical_name(self) -> &'static str {
                self.meta().name
            }

            pub fn return_type(self) -> ValueType {
                self.meta().return_type
            }

            pub fn can_restructure(self) -> bool {
                self.meta().can_restructure
            }

            pub fn has_unique_restructure(self) -> bool {
                self.meta().has_unique_restructure
            }
        }
    };
}

use ValueType::{Int, Str};

impl BuiltinMethodId {
    pub fn is_llm_opt_in(self) -> bool {
        matches!(
            self,
            Self::LlmReady
                | Self::LlmLastError
                | Self::LlmCharaBrief
                | Self::LlmJsonInt
                | Self::LlmJsonStr
                | Self::LlmJsonBool
                | Self::LlmEscapeHtml
                | Self::LlmHistoryCount
                | Self::LlmCharaProfile
                | Self::LlmMemCount
                | Self::LlmImageReady
        )
    }
}

define_builtin_methods! {
    // Character data & CSV queries
    (GetChara, "GETCHARA", Int, false, false),
    (GetSpChara, "GETSPCHARA", Int, false, false),
    (CsvName, "CSVNAME", Str, true, false),
    (CsvCallName, "CSVCALLNAME", Str, true, false),
    (CsvNickName, "CSVNICKNAME", Str, true, false),
    (CsvMasterName, "CSVMASTERNAME", Str, true, false),
    (CsvCStr, "CSVCSTR", Str, true, false),
    (CsvBase, "CSVBASE", Int, true, false),
    (CsvAbl, "CSVABL", Int, true, false),
    (CsvMark, "CSVMARK", Int, true, false),
    (CsvExp, "CSVEXP", Int, true, false),
    (CsvRelation, "CSVRELATION", Int, true, false),
    (CsvTalent, "CSVTALENT", Int, true, false),
    (CsvCFlag, "CSVCFLAG", Int, true, false),
    (CsvEquip, "CSVEQUIP", Int, true, false),
    (CsvJuel, "CSVJUEL", Int, true, false),
    (FindChara, "FINDCHARA", Int, false, false),
    (FindLastChara, "FINDLASTCHARA", Int, false, false),
    (ExistCsv, "EXISTCSV", Int, true, false),
    // Emuera.NET: 名前からキャラ番号を引く (該当なしは -1)
    (GetCsvNoByName, "GETCSVNOBYNAME", Int, true, false),
    (GetCsvNoByCallName, "GETCSVNOBYCALLNAME", Int, true, false),
    (GetCsvNoByNickName, "GETCSVNOBYNICKNAME", Int, true, false),
    (GetCsvNoByMasterName, "GETCSVNOBYMASTERNAME", Int, true, false),

    // General / console / save queries
    (VarSize, "VARSIZE", Int, true, true),
    (ChkFont, "CHKFONT", Int, true, false),
    (ChkData, "CHKDATA", Int, false, false),
    (IsSkip, "ISSKIP", Int, false, false),
    (MouseSkip, "MOUSESKIP", Int, false, false),
    (MesSkip, "MESSKIP", Int, false, false),
    (GetColor, "GETCOLOR", Int, false, false),
    (GetDefColor, "GETDEFCOLOR", Int, true, false),
    (GetFocusColor, "GETFOCUSCOLOR", Int, true, false),
    (GetBgColor, "GETBGCOLOR", Int, false, false),
    (GetDefBgColor, "GETDEFBGCOLOR", Int, true, false),
    (GetStyle, "GETSTYLE", Int, false, false),
    (GetFont, "GETFONT", Str, false, false),
    (BarStr, "BARSTR", Str, true, false),
    (CurrentAlign, "CURRENTALIGN", Str, false, false),
    (CurrentRedraw, "CURRENTREDRAW", Int, false, false),
    (ColorFromName, "COLOR_FROMNAME", Int, true, false),
    (ColorFromRgb, "COLOR_FROMRGB", Int, true, false),
    (ChkCharaData, "CHKCHARADATA", Int, false, false),
    (FindCharaData, "FIND_CHARADATA", Int, false, false),

    // Constants & time
    (MoneyStr, "MONEYSTR", Str, true, false),
    (PrintCPerLine, "PRINTCPERLINE", Int, true, false),
    (PrintCLength, "PRINTCLENGTH", Int, true, false),
    (SaveNos, "SAVENOS", Int, true, false),
    (GetTime, "GETTIME", Int, false, false),
    (GetTimes, "GETTIMES", Str, false, false),
    (GetMillisecond, "GETMILLISECOND", Int, false, false),
    (GetSecond, "GETSECOND", Int, false, false),

    // Math
    (Rand, "RAND", Int, false, false),
    (Min, "MIN", Int, true, false),
    (Max, "MAX", Int, true, false),
    (Abs, "ABS", Int, true, false),
    (Power, "POWER", Int, true, false),
    (Sqrt, "SQRT", Int, true, false),
    (Cbrt, "CBRT", Int, true, false),
    (Log, "LOG", Int, true, false),
    (Log10, "LOG10", Int, true, false),
    (Exponent, "EXPONENT", Int, true, false),
    (Sign, "SIGN", Int, true, false),
    (Limit, "LIMIT", Int, true, false),

    // Variable & array operations
    (SumArray, "SUMARRAY", Int, false, true),
    (SumCArray, "SUMCARRAY", Int, false, false),
    (Match, "MATCH", Int, false, true),
    (CMatch, "CMATCH", Int, false, true),
    (GroupMatch, "GROUPMATCH", Int, false, false),
    (NoSames, "NOSAMES", Int, false, false),
    (AllSames, "ALLSAMES", Int, false, false),
    (MaxArray, "MAXARRAY", Int, false, true),
    (MaxCArray, "MAXCARRAY", Int, false, false),
    (MinArray, "MINARRAY", Int, false, true),
    (MinCArray, "MINCARRAY", Int, false, false),
    (GetBit, "GETBIT", Int, true, false),
    (GetNum, "GETNUM", Int, true, true),
    (ErdName, "ERDNAME", Str, true, true),
    (GetPalamLv, "GETPALAMLV", Int, false, false),
    (GetExpLv, "GETEXPLV", Int, false, false),
    (FindElement, "FINDELEMENT", Int, true, true),
    (FindLastElement, "FINDLASTELEMENT", Int, true, true),
    (InRange, "INRANGE", Int, true, false),
    (InRangeArray, "INRANGEARRAY", Int, false, true),
    (InRangeCArray, "INRANGECARRAY", Int, false, false),
    (GetNumB, "GETNUMB", Int, true, true),
    (ArrayMSort, "ARRAYMSORT", Int, false, true),

    // Strings & config
    (StrLenS, "STRLENS", Int, true, false),
    (StrLenSU, "STRLENSU", Int, true, false),
    (SubString, "SUBSTRING", Str, true, false),
    (SubStringU, "SUBSTRINGU", Str, true, false),
    (StrFind, "STRFIND", Int, true, false),
    (StrFindU, "STRFINDU", Int, true, false),
    (StrCount, "STRCOUNT", Int, true, false),
    (ToStr, "TOSTR", Str, true, false),
    (ToInt, "TOINT", Int, true, false),
    (ToUpper, "TOUPPER", Str, true, false),
    (ToLower, "TOLOWER", Str, true, false),
    (ToHalf, "TOHALF", Str, true, false),
    (ToFull, "TOFULL", Str, true, false),
    (LineIsEmpty, "LINEISEMPTY", Int, false, false),
    (Replace, "REPLACE", Str, true, true),
    (Unicode, "UNICODE", Str, true, false),
    (UnicodeByte, "UNICODEBYTE", Int, true, false),
    (Convert, "CONVERT", Str, true, false),
    (IsNumeric, "ISNUMERIC", Int, true, false),
    (Escape, "ESCAPE", Str, true, false),
    (EncodeToUni, "ENCODETOUNI", Int, true, false),
    // Emuera.NET: UTF-8 バイト列の xxHash32 (seed 0)
    (HashXxh32, "HASH_XXH32", Int, false, false),
    (CharAtU, "CHARATU", Str, true, false),
    (GetLineStr, "GETLINESTR", Str, true, false),
    (StrForm, "STRFORM", Str, true, true),
    (StrJoin, "STRJOIN", Str, true, true),
    (GetConfig, "GETCONFIG", Int, true, false),
    (GetConfigS, "GETCONFIGS", Str, true, false),

    // HTML
    (HtmlGetPrintedStr, "HTML_GETPRINTEDSTR", Str, false, false),
    (HtmlPopPrintingStr, "HTML_POPPRINTINGSTR", Str, false, false),
    (HtmlToPlainText, "HTML_TOPLAINTEXT", Str, false, false),
    (HtmlEscape, "HTML_ESCAPE", Str, false, false),

    // Sprites, graphics, window input & text files
    (SpriteCreated, "SPRITECREATED", Int, false, false),
    (SpriteWidth, "SPRITEWIDTH", Int, false, false),
    (SpriteHeight, "SPRITEHEIGHT", Int, false, false),
    (SpriteMove, "SPRITEMOVE", Int, false, false),
    (SpriteSetPos, "SPRITESETPOS", Int, false, false),
    (SpritePosX, "SPRITEPOSX", Int, false, false),
    (SpritePosY, "SPRITEPOSY", Int, false, false),
    (ClientWidth, "CLIENTWIDTH", Int, false, false),
    (ClientHeight, "CLIENTHEIGHT", Int, false, false),
    (GetKey, "GETKEY", Int, false, false),
    (GetKeyTriggered, "GETKEYTRIGGERED", Int, false, false),
    (MouseX, "MOUSEX", Int, false, false),
    (MouseY, "MOUSEY", Int, false, false),
    (IsActive, "ISACTIVE", Int, false, false),
    (SaveText, "SAVETEXT", Int, false, false),
    (LoadText, "LOADTEXT", Str, false, false),
    // EM+EE Phase 5 (methods/runtime_bridge.rs)
    (GDrawText, "GDRAWTEXT", Int, false, false),
    (GDrawLine, "GDRAWLINE", Int, false, false),
    (GDashStyle, "GDASHSTYLE", Int, false, false),
    (GDrawGWithRotate, "GDRAWGWITHROTATE", Int, false, false),
    (GGetFont, "GGETFONT", Str, false, false),
    (GGetFontSize, "GGETFONTSIZE", Int, false, false),
    (GGetFontStyle, "GGETFONTSTYLE", Int, false, false),
    (GGetTextSize, "GGETTEXTSIZE", Int, false, false),
    (GGetPen, "GGETPEN", Int, false, false),
    (GGetPenWidth, "GGETPENWIDTH", Int, false, false),
    (GGetBrush, "GGETBRUSH", Int, false, false),
    (SpriteDisposeAll, "SPRITEDISPOSEALL", Int, false, false),
    (ExistSound, "EXISTSOUND", Int, false, false),
    (MoveTextBox, "MOVETEXTBOX", Int, false, false),
    (ResumeTextBox, "RESUMETEXTBOX", Int, false, false),
    // EM+EE Phase 2 (methods/reflect.rs)
    (ExistFunction, "EXISTFUNCTION", Int, false, false),
    (ExistMeth, "EXISTMETH", Int, false, false),
    (GetMeth, "GETMETH", Int, false, false),
    (GetMethS, "GETMETHS", Str, false, false),
    (ExistVar, "EXISTVAR", Int, false, false),
    (EnumFuncBeginsWith, "ENUMFUNCBEGINSWITH", Int, false, false),
    (EnumFuncEndsWith, "ENUMFUNCENDSWITH", Int, false, false),
    (EnumFuncWith, "ENUMFUNCWITH", Int, false, false),
    (EnumVarBeginsWith, "ENUMVARBEGINSWITH", Int, false, false),
    (EnumVarEndsWith, "ENUMVARENDSWITH", Int, false, false),
    (EnumVarWith, "ENUMVARWITH", Int, false, false),
    (EnumMacroBeginsWith, "ENUMMACROBEGINSWITH", Int, false, false),
    (EnumMacroEndsWith, "ENUMMACROENDSWITH", Int, false, false),
    (EnumMacroWith, "ENUMMACROWITH", Int, false, false),
    (IsDefined, "ISDEFINED", Int, false, false),
    (GetVar, "GETVAR", Int, false, false),
    (GetVarS, "GETVARS", Str, false, false),
    (SetVar, "SETVAR", Int, false, false),
    (VarSetEx, "VARSETEX", Int, false, false),
    (RegExpMatch, "REGEXPMATCH", Int, false, false),
    (EnumFiles, "ENUMFILES", Int, false, false),
    (ExistFile, "EXISTFILE", Int, false, false),
    (GetMemoryUsage, "GETMEMORYUSAGE", Int, false, false),
    (ClearMemory, "CLEARMEMORY", Int, false, false),
    (GetDoingFunction, "GETDOINGFUNCTION", Str, false, false),
    (GetDisplayLine, "GETDISPLAYLINE", Str, false, false),
    (HtmlStringLen, "HTML_STRINGLEN", Int, false, false),
    (HtmlStringLines, "HTML_STRINGLINES", Int, false, false),
    (HtmlSubString, "HTML_SUBSTRING", Str, false, false),
    (GCreated, "GCREATED", Int, false, false),
    (GWidth, "GWIDTH", Int, false, false),
    (GHeight, "GHEIGHT", Int, false, false),
    (GGetColor, "GGETCOLOR", Int, false, false),
    (SpriteGetColor, "SPRITEGETCOLOR", Int, false, false),
    (GCreate, "GCREATE", Int, false, false),
    (GCreateFromFile, "GCREATEFROMFILE", Int, false, false),
    (GDispose, "GDISPOSE", Int, false, false),
    (GClear, "GCLEAR", Int, false, false),
    (GFillRectangle, "GFILLRECTANGLE", Int, false, false),
    (GDrawSprite, "GDRAWSPRITE", Int, false, true),
    (GSetColor, "GSETCOLOR", Int, false, false),
    (GDrawG, "GDRAWG", Int, false, true),
    (GDrawGWithMask, "GDRAWGWITHMASK", Int, false, false),
    (GSetBrush, "GSETBRUSH", Int, false, false),
    (GSetFont, "GSETFONT", Int, false, false),
    (GSetPen, "GSETPEN", Int, false, false),
    (SpriteCreate, "SPRITECREATE", Int, false, false),
    (SpriteDispose, "SPRITEDISPOSE", Int, false, false),
    (CbgSetG, "CBGSETG", Int, false, false),
    (CbgSetSprite, "CBGSETSPRITE", Int, false, false),
    (CbgClear, "CBGCLEAR", Int, false, false),
    (CbgClearButton, "CBGCLEARBUTTON", Int, false, false),
    (CbgRemoveRange, "CBGREMOVERANGE", Int, false, false),
    (CbgRemoveBMap, "CBGREMOVEBMAP", Int, false, false),
    (CbgSetBMapG, "CBGSETBMAPG", Int, false, false),
    (CbgSetButtonSprite, "CBGSETBUTTONSPRITE", Int, false, false),
    (GSave, "GSAVE", Int, false, false),
    (GLoad, "GLOAD", Int, false, false),
    (SpriteAnimeCreate, "SPRITEANIMECREATE", Int, false, false),
    (SpriteAnimeAddFrame, "SPRITEANIMEADDFRAME", Int, false, false),
    (SetAnimeTimer, "SETANIMETIMER", Int, false, false),

    // Opt-in LLM queries
    (LlmReady, "LLM_READY", Int, false, false),
    (LlmLastError, "LLM_LAST_ERROR", Str, false, false),
    (LlmCharaBrief, "LLM_CHARA_BRIEF", Str, false, false),
    (LlmJsonInt, "LLM_JSON_INT", Int, false, false),
    (LlmJsonStr, "LLM_JSON_STR", Str, false, false),
    (LlmJsonBool, "LLM_JSON_BOOL", Int, false, false),
    (LlmEscapeHtml, "LLM_ESCAPE_HTML", Str, false, false),
    (LlmHistoryCount, "LLM_HISTORY_COUNT", Int, false, false),
    (LlmCharaProfile, "LLM_CHARA_PROFILE", Str, false, false),
    (LlmMemCount, "LLM_MEM_COUNT", Int, false, false),
    (LlmImageReady, "LLM_IMAGE_READY", Int, false, false),
    (ArrayMSortEx, "ARRAYMSORTEX", Int, false, true),
    (XmlDocument, "XML_DOCUMENT", Int, false, true),
    (XmlRelease, "XML_RELEASE", Int, false, true),
    (XmlExist, "XML_EXIST", Int, false, true),
    (XmlToStr, "XML_TOSTR", Str, false, true),
    (XmlGet, "XML_GET", Int, false, true),
    (XmlGetByName, "XML_GET_BYNAME", Int, false, true),
    (XmlSet, "XML_SET", Int, false, true),
    (XmlSetByName, "XML_SET_BYNAME", Int, false, true),
    (XmlAddNode, "XML_ADDNODE", Int, false, true),
    (XmlAddNodeByName, "XML_ADDNODE_BYNAME", Int, false, true),
    (XmlRemoveNode, "XML_REMOVENODE", Int, false, true),
    (XmlRemoveNodeByName, "XML_REMOVENODE_BYNAME", Int, false, true),
    (XmlReplace, "XML_REPLACE", Int, false, true),
    (XmlReplaceByName, "XML_REPLACE_BYNAME", Int, false, true),
    (XmlAddAttribute, "XML_ADDATTRIBUTE", Int, false, true),
    (XmlAddAttributeByName, "XML_ADDATTRIBUTE_BYNAME", Int, false, true),
    (XmlRemoveAttribute, "XML_REMOVEATTRIBUTE", Int, false, true),
    (XmlRemoveAttributeByName, "XML_REMOVEATTRIBUTE_BYNAME", Int, false, true),
    (MapCreate, "MAP_CREATE", Int, false, true),
    (MapExist, "MAP_EXIST", Int, false, true),
    (MapRelease, "MAP_RELEASE", Int, false, true),
    (MapGet, "MAP_GET", Str, false, true),
    (MapHas, "MAP_HAS", Int, false, true),
    (MapSet, "MAP_SET", Int, false, true),
    (MapRemove, "MAP_REMOVE", Int, false, true),
    (MapSize, "MAP_SIZE", Int, false, true),
    (MapClear, "MAP_CLEAR", Int, false, true),
    (MapGetKeys, "MAP_GETKEYS", Str, false, true),
    (MapToXml, "MAP_TOXML", Str, false, true),
    (MapFromXml, "MAP_FROMXML", Int, false, true),
    (DtCreate, "DT_CREATE", Int, false, true),
    (DtExist, "DT_EXIST", Int, false, true),
    (DtRelease, "DT_RELEASE", Int, false, true),
    (DtClear, "DT_CLEAR", Int, false, true),
    (DtNoCase, "DT_NOCASE", Int, false, true),
    (DtColumnAdd, "DT_COLUMN_ADD", Int, false, true),
    (DtColumnExist, "DT_COLUMN_EXIST", Int, false, true),
    (DtColumnRemove, "DT_COLUMN_REMOVE", Int, false, true),
    (DtColumnLength, "DT_COLUMN_LENGTH", Int, false, true),
    (DtColumnNames, "DT_COLUMN_NAMES", Int, false, true),
    (DtRowAdd, "DT_ROW_ADD", Int, false, true),
    (DtRowSet, "DT_ROW_SET", Int, false, true),
    (DtRowRemove, "DT_ROW_REMOVE", Int, false, true),
    (DtRowLength, "DT_ROW_LENGTH", Int, false, true),
    (DtCellGet, "DT_CELL_GET", Int, false, true),
    (DtCellGetS, "DT_CELL_GETS", Str, false, true),
    (DtCellIsNull, "DT_CELL_ISNULL", Int, false, true),
    (DtCellSet, "DT_CELL_SET", Int, false, true),
    (DtSelect, "DT_SELECT", Int, false, true),
    (DtToXml, "DT_TOXML", Str, false, true),
    (DtFromXml, "DT_FROMXML", Int, false, true),
    (MouseB, "MOUSEB", Str, false, false),
    (GetTextBox, "GETTEXTBOX", Str, false, false),
    (SetTextBox, "SETTEXTBOX", Int, false, false),
    (FlowInput, "FLOWINPUT", Int, false, false),
    (FlowInputs, "FLOWINPUTS", Int, false, false),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_discriminants_match_table_indices() {
        for (idx, meta) in BUILTIN_METHODS.iter().enumerate() {
            assert_eq!(meta.id as usize, idx, "mismatch at {}", meta.name);
        }
        assert_eq!(BUILTIN_METHODS.len(), 278);
    }
}
