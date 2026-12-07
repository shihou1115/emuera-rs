// dialogs-config.mjs — Game configuration schema, headless model, and ConfigDialog UI.

import { el, openModal, tabs } from "./dialogs-modal.mjs";
import { ipcErrorText } from "./diag-explain.mjs";

const ENUMS = {
  text_drawing_mode: ["Graphics", "TextRenderer", "WinApi"],
  reduce_argument_on_load: ["Yes", "Once", "No"],
  function_not_found_warning: ["Ignore", "Later", "Once", "Display"],
  function_not_called_warning: ["Ignore", "Later", "Once", "Display"],
  use_language: ["Japanese", "Korean", "ChineseHans", "ChineseHant"],
  editor_type: ["Sakura", "TeraPad", "EmEditor", "UserSetting"],
};

/** Short explanations shown under the label (only where the label alone is not enough). */
export const CONFIG_DESCRIPTIONS = {
  use_erd: "ERHで定義した変数にCSVまたはERDファイルで識別名を付けられるようにします。",
  varsize_dim_config: "VARSIZE()の第2引数の次元番号をERDと同じ1始まり（1, 2, 3）にします。",
  check_duplicate_identifier: "ERDの識別子とローカル変数の名前が重複している場合に起動時警告を出します。",
  replace_continuation_br: "{ } による行連結で改行の代わりに挿入する文字列。",
  valid_extension: "LOADTEXT / SAVETEXT でファイルパス指定時に許可する拡張子（カンマ区切り）。",
  forbid_update_check: "UPDATECHECK命令を実行せず無効化します。",
  zip_save_data: "バイナリ形式のセーブデータを圧縮して保存します。",
  allow_multiple_instances: "同じゲームを複数同時に起動できるようにします。",
  allow_long_input_by_mouse: "1文字入力の待ちでも、ボタンのクリックなら2文字以上を入力できるようにします。",
  window_x: "ゲーム画面の幅（ピクセル）。",
  window_y: "ゲーム画面の高さ（ピクセル）。",
  max_log: "保持する履歴（バックログ）の最大行数。",
  scroll_height: "マウスホイール1回でスクロールする行数。",
  skip_frame: "処理が重いときに描画を省略してよい最大フレーム数。",
  font_name: "ゲーム画面のフォント。レイアウトが崩れないよう等幅フォントを推奨します。",
  line_height: "1行の高さ（ピクセル）。フォントサイズより小さいと文字が重なります。",
  focus_color: "マウスが乗っているボタンの文字色。",
  log_color: "履歴を遡って表示している間の文字色。",
  button_wrap: "ボタンの文字列が行末で途中改行されないようにします。",
  print_c_per_line: "PRINTC 系で1行に並べる項目数。",
  print_c_length: "PRINTC 系で揃える1項目の幅（半角文字数）。",
  search_subdirectory: "ERB / CSV フォルダのサブフォルダも読み込みます。",
  sort_with_filename: "ERB をファイル名順に読み込みます。",
  infinite_loop_alert_time: "処理がこの時間（ミリ秒）続いたら無限ループの可能性を警告します。",
  display_warning_level: "このレベル以上の警告だけを表示します（0 = すべて、1 = 通常以上、2 = エラー以上）。",
  reduce_argument_on_load: "命令の引数を読み込み時に解析しておくかどうか。",
  ignore_uncalled_function: "どこからも呼ばれない関数の解析を省きます。",
  function_not_found_warning: "存在しない関数を呼ぶ処理を見つけたときの警告の出し方。",
  function_not_called_warning: "どこからも呼ばれない関数があるときの警告の出し方。",
  last_key: "セーブデータの互換性チェックに使う値。通常は変更しません。",
  save_data_nos: "セーブ・ロード画面に一度に表示するセーブデータの数。",
  text_editor: "エラー行を開くときに使うテキストエディタのパス。",
  editor_argument: "エディタに行番号を渡す引数の書式。",
  compati_error_line: "解釈できない行があっても起動を続けます（その行は実行時にエラーになります）。",
  use_save_folder: "セーブデータをゲームフォルダ直下ではなく sav フォルダに保存します。",
  system_save_in_binary: "セーブデータをバイナリ形式で保存します。",
};

// [key, ConfigCode::code_name(), japanese label, type]
const F = (key, code, label, type = "bool") => ({ key, code, label, type, options: ENUMS[key], desc: CONFIG_DESCRIPTIONS[key] ?? "" });

export const CONFIG_TABS = [
  {
    id: "env",
    title: "環境 / 表示",
    fields: [
      F("use_mouse", "UseMouse", "マウスを使用する"),
      F("use_menu", "UseMenu", "メニューを使用する"),
      F("use_debug_command", "UseDebugCommand", "デバッグコマンドを使用する"),
      F("allow_multiple_instances", "AllowMultipleInstances", "多重起動を許可する"),
      F("auto_save", "AutoSave", "オートセーブを行なう"),
      F("use_key_macro", "UseKeyMacro", "キーボードマクロを使用する"),
      F("allow_long_input_by_mouse", "AllowLongInputByMouse", "ONEINPUT系命令でマウスによる2文字以上の入力を許可する"),
      F("sizable_window", "SizableWindow", "ウィンドウの高さを可変にする"),
      F("text_drawing_mode", "TextDrawingMode", "描画インターフェース", "enum"),
      F("window_x", "WindowX", "ウィンドウ幅", "int"),
      F("window_y", "WindowY", "ウィンドウ高さ", "int"),
      F("set_window_pos", "SetWindowPos", "起動時のウィンドウ位置を指定する"),
      F("window_pos_x", "WindowPosX", "ウィンドウ位置X", "int"),
      F("window_pos_y", "WindowPosY", "ウィンドウ位置Y", "int"),
      F("window_maximized", "WindowMaximixed", "起動時にウィンドウを最大化する"),
      F("max_log", "MaxLog", "履歴ログの行数", "int"),
      F("scroll_height", "ScrollHeight", "スクロール行数", "int"),
      F("fps", "FPS", "フレーム毎秒", "int"),
      F("skip_frame", "SkipFrame", "最大スキップフレーム数", "int"),
    ],
  },
  {
    id: "text",
    title: "テキスト / 色",
    fields: [
      F("font_name", "FontName", "フォント名", "string"),
      F("font_size", "FontSize", "フォントサイズ", "int"),
      F("line_height", "LineHeight", "一行の高さ", "int"),
      F("fore_color", "ForeColor", "文字色", "color"),
      F("back_color", "BackColor", "背景色", "color"),
      F("focus_color", "FocusColor", "選択中文字色", "color"),
      F("log_color", "LogColor", "履歴文字色", "color"),
      F("button_wrap", "ButtonWrap", "ボタンの途中で行を折りかえさない"),
      F("print_c_per_line", "PrintCPerLine", "PRINTCを並べる数", "int"),
      F("print_c_length", "PrintCLength", "PRINTCの文字数", "int"),
    ],
  },
  {
    id: "system",
    title: "システム / 解析",
    fields: [
      F("ignore_case", "IgnoreCase", "大文字小文字の違いを無視する"),
      F("use_rename_file", "UseRenameFile", "_Rename.csvを利用する"),
      F("use_replace_file", "UseReplaceFile", "_Replace.csvを利用する"),
      F("search_subdirectory", "SearchSubdirectory", "サブディレクトリを検索する"),
      F("sort_with_filename", "SortWithFilename", "読み込み順をファイル名順にソートする"),
      F("infinite_loop_alert_time", "InfiniteLoopAlertTime", "無限ループ警告までのミリ秒数", "int"),
      F("display_warning_level", "DisplayWarningLevel", "表示する最低警告レベル", "int"),
      F("display_report", "DisplayReport", "ロード時にレポートを表示する"),
      F("reduce_argument_on_load", "ReduceArgumentOnLoad", "ロード時に引数を解析する", "enum"),
      F("ignore_uncalled_function", "IgnoreUncalledFunction", "呼び出されなかった関数を無視する"),
      F("function_not_found_warning", "FunctionNotFoundWarning", "関数が見つからない警告の扱い", "enum"),
      F("function_not_called_warning", "FunctionNotCalledWarning", "関数が呼び出されなかった警告の扱い", "enum"),
      F("change_master_name_if_debug", "ChangeMasterNameIfDebug", "デバッグコマンドを使用した時にMASTERの名前を変更する"),
      F("last_key", "LastKey", "最終更新コード", "int"),
      F("save_data_nos", "SaveDataNos", "表示するセーブデータ数", "int"),
      F("warn_back_compatibility", "WarnBackCompatibility", "eramaker互換性に関する警告を表示する"),
      F("allow_function_overloading", "AllowFunctionOverloading", "システム関数の上書きを許可する"),
      F("warn_function_overloading", "WarnFunctionOverloading", "システム関数が上書きされたとき警告を表示する"),
      F("warn_normal_function_overloading", "WarnNormalFunctionOverloading", "同名の非イベント関数が複数定義されたとき警告する"),
      F("text_editor", "TextEditor", "関連づけるテキストエディタ", "string"),
      F("editor_type", "EditorType", "テキストエディタコマンドライン指定", "enum"),
      F("editor_argument", "EditorArgument", "エディタに渡す行指定引数", "string"),
      F("use_erd", "UseERD", "ERD機能を利用する"),
      F("varsize_dim_config", "VarsizeDimConfig", "VARSIZEの次元指定をERD機能に合わせる"),
      F("check_duplicate_identifier", "CheckDuplicateIdentifier", "ERDで定義した識別子とローカル変数の重複を確認する"),
      F("replace_continuation_br", "ReplaceContinuationBR", "行連結の改行コードの置換文字列", "string"),
      F("valid_extension", "ValidExtension", "LOADTEXTとSAVETEXTで使える拡張子", "string"),
      F("forbid_update_check", "ForbidUpdateCheck", "UPDATECHECKを許可しない"),
    ],
  },
  {
    id: "compat",
    title: "互換オプション",
    fields: [
      F("compati_error_line", "CompatiErrorLine", "解釈不可能な行があっても実行する"),
      F("compati_callname", "CompatiCALLNAME", "CALLNAMEが空文字列の時にNAMEを代入する"),
      F("use_save_folder", "UseSaveFolder", "セーブデータをsavフォルダ内に作成する"),
      F("compati_rand", "CompatiRAND", "擬似変数RANDの仕様をeramakerに合わせる"),
      F("compati_function_noignore_case", "CompatiFunctionNoignoreCase", "関数・属性については大文字小文字を無視しない"),
      F("system_allow_full_space", "SystemAllowFullSpace", "全角スペースをホワイトスペースに含める"),
      F("system_save_in_utf8", "SystemSaveInUTF8", "セーブデータをUTF-8で保存する"),
      F("system_save_in_binary", "SystemSaveInBinary", "セーブデータをバイナリ形式で保存する"),
      F("zip_save_data", "ZipSaveData", "セーブデータを圧縮して保存する"),
      F("compati_linefeed_as_1739", "CompatiLinefeedAs1739", "ver1739以前の非ボタン折り返しを再現する"),
      F("use_language", "useLanguage", "内部で使用する東アジア言語", "enum"),
      F("compati_call_event", "CompatiCallEvent", "イベント関数のCALLを許可する"),
      F("compati_sp_chara", "CompatiSPChara", "SPキャラを使用する"),
      F("compati_func_arg_optional", "CompatiFuncArgOptional", "ユーザー関数の全ての引数の省略を許可する"),
      F("compati_func_arg_auto_convert", "CompatiFuncArgAutoConvert", "ユーザー関数の引数に自動的にTOSTRを補完する"),
      F("system_ignore_triple_symbol", "SystemIgnoreTripleSymbol", "FORM中の三連記号を展開しない"),
      F("times_not_rigorous_calculation", "TimesNotRigorousCalculation", "TIMESの計算をeramakerにあわせる"),
      F("system_no_target", "SystemNoTarget", "キャラクタ変数の引数を補完しない"),
      F("system_ignore_string_set", "SystemIgnoreStringSet", "文字列変数の代入に文字列式を強制する"),
    ],
  },
];

export const CONFIG_FIELDS = CONFIG_TABS.flatMap((t) => t.fields);

export function colorToHex(c) {
  const h = (n) => Math.max(0, Math.min(255, n | 0)).toString(16).padStart(2, "0");
  return `#${h(c?.r ?? 0)}${h(c?.g ?? 0)}${h(c?.b ?? 0)}`;
}

export function hexToColor(s) {
  const m = /^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(String(s).trim());
  if (!m) return null;
  return { r: parseInt(m[1], 16), g: parseInt(m[2], 16), b: parseInt(m[3], 16) };
}

/** Coerce a raw UI value to the field's JSON type; returns `undefined` when invalid. */
export function coerceFieldValue(field, raw) {
  switch (field.type) {
    case "bool":
      return !!raw;
    case "int": {
      const n = typeof raw === "number" ? raw : Number(String(raw).trim());
      return Number.isFinite(n) && String(raw).trim() !== "" ? Math.trunc(n) : undefined;
    }
    case "color":
      return typeof raw === "object" && raw ? raw : (hexToColor(raw) ?? undefined);
    case "enum":
      return field.options.includes(raw) ? raw : undefined;
    default:
      return String(raw ?? "");
  }
}

const sameValue = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** Case-insensitive match of a search query against a field's label, code name and description. */
export function fieldMatches(field, query) {
  const q = String(query ?? "").trim().toLowerCase();
  if (!q) return true;
  return [field.label, field.code, field.key, field.desc].some((t) => String(t ?? "").toLowerCase().includes(q));
}

export function createConfigModel(invoke) {
  let original = null;
  let draft = null;
  let defaults = null;
  let fixed = new Set();
  const model = {
    get config() { return draft; },
    get fixedKeys() { return [...fixed]; },
    get dirty() { return JSON.stringify(original) !== JSON.stringify(draft); },
    get hasDefaults() { return !!defaults; },
    async load() {
      const res = await invoke("get_config", {});
      original = res.config;
      draft = JSON.parse(JSON.stringify(res.config));
      defaults = res.defaults ? JSON.parse(JSON.stringify(res.defaults)) : null;
      fixed = new Set(res.fixed_keys ?? []);
      return model;
    },
    /** Value differs from what was loaded (unsaved edit). */
    isChanged(key) { return !!draft && !sameValue(draft[key], original?.[key]); },
    /** Value differs from the built-in default (false when defaults are unknown). */
    differsFromDefault(key) { return !!defaults && !!draft && key in defaults && !sameValue(draft[key], defaults[key]); },
    defaultOf(key) { return defaults?.[key]; },
    /** Resets one field to its default; false if locked or no default is known. */
    resetToDefault(key) {
      const field = CONFIG_FIELDS.find((f) => f.key === key);
      if (!field || !draft || !defaults || !(key in defaults) || model.isFixed(field)) return false;
      draft[key] = JSON.parse(JSON.stringify(defaults[key]));
      return true;
    },
    /** Resets every editable (non-fixed) field; returns the keys that changed. */
    resetAllToDefault() {
      const changed = [];
      for (const f of CONFIG_FIELDS) if (model.differsFromDefault(f.key) && model.resetToDefault(f.key)) changed.push(f.key);
      return changed;
    },
    isFixed(field) { return fixed.has(field.code); },
    /** Returns true when applied; false if locked by _fixed.config or invalid. */
    set(key, raw) {
      const field = CONFIG_FIELDS.find((f) => f.key === key);
      if (!field || !draft || model.isFixed(field)) return false;
      const v = coerceFieldValue(field, raw);
      if (v === undefined) return false;
      draft[key] = v;
      return true;
    },
    get(key) { return draft?.[key]; },
    reset() { draft = JSON.parse(JSON.stringify(original)); },
    /** reboot=false → "保存 (適用のみ)", reboot=true → "保存して再起動". */
    async save(reboot) {
      return invoke("save_config", { config: draft, reboot: !!reboot });
    },
  };
  return model;
}

/**
 * External editor presets (v0.1.8 E). Templates follow editor_open.rs: token 0 is the program (no
 * placeholder), `"…"` groups one argument, and `{file}` `{line}` `{column}` `{dir}` are substituted
 * inside already-split arguments. `code` / `cursor` resolve to `.cmd` launchers, so the literal parts
 * avoid batch metacharacters (`"` only groups, it is not passed on).
 */
export const EDITOR_PRESETS = [
  { id: "os", label: "OS 既定 (空欄)", template: "" },
  { id: "vscode", label: "VS Code", template: 'code -g "{file}:{line}:{column}"' },
  { id: "cursor", label: "Cursor", template: 'cursor -g "{file}:{line}:{column}"' },
  { id: "sakura", label: "サクラエディタ", template: 'sakura -Y={line} -X={column} "{file}"' },
];
export const EDITOR_PLACEHOLDERS = ["{file}", "{line}", "{column}", "{dir}"];

/**
 * Splits a template into its program token (unquoted, as `editor_open.rs` tokenizes it: whitespace
 * separates, `"…"` groups, `""` inside quotes is `"`) and the raw argument text after it.
 */
export function splitEditorTemplate(template) {
  const text = String(template ?? "").trim();
  let program = "";
  let quoted = false;
  let i = 0;
  for (; i < text.length; i++) {
    const ch = text[i];
    if (quoted) {
      if (ch === '"') {
        if (text[i + 1] === '"') { program += '"'; i++; } else quoted = false;
      } else program += ch;
    } else if (ch === '"') quoted = true;
    else if (/\s/.test(ch)) break;
    else program += ch;
  }
  return { program, args: text.slice(i).trim() };
}

/** Quotes a program path for a template when it contains whitespace or quotes. */
export function quoteEditorProgram(path) {
  const text = String(path ?? "");
  return /[\s"]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
}

const DEFAULT_EDITOR_ARGS = '"{file}"';
const normalizeArgs = (args) => String(args ?? "").trim().replace(/\s+/g, " ");
/** Argument parts that come from a preset (or the plain default), i.e. not the player's own. */
const PRESET_EDITOR_ARGS = new Set([DEFAULT_EDITOR_ARGS,
  ...EDITOR_PRESETS.filter((p) => p.template).map((p) => normalizeArgs(splitEditorTemplate(p.template).args))]);

/** Preset arguments for an editor executable, from its file name. */
export function inferEditorArgs(path) {
  const name = String(path ?? "").split(/[\\/]/).pop().toLowerCase();
  const stem = name.replace(/\.(exe|cmd|bat|com|sh|appimage)$/, "");
  if (stem.startsWith("sakura")) return '-Y={line} -X={column} "{file}"';
  if (["code", "code-insiders", "codium", "cursor"].includes(stem)) return '-g "{file}:{line}:{column}"';
  return DEFAULT_EDITOR_ARGS;
}

/**
 * The template after picking `path` as the editor program: the path is quoted when it contains
 * spaces, and the player's own arguments are kept; preset or missing arguments are replaced by the
 * ones inferred from the executable name (sakura / VS Code / Cursor / plain `"{file}"`).
 */
export function editorTemplateForExecutable(path, currentTemplate = "") {
  const { args } = splitEditorTemplate(currentTemplate);
  const own = args && !PRESET_EDITOR_ARGS.has(normalizeArgs(args));
  return `${quoteEditorProgram(path)} ${own ? args : inferEditorArgs(path)}`;
}

/**
 * Headless model for `get_editor_settings` / `save_editor_settings`. A backend without these commands
 * (or one that rejects) leaves `available` false instead of throwing, so the config dialog still opens.
 */
export function createEditorSettingsModel(invoke) {
  const model = {
    available: false,
    template: "",
    saved: "",
    error: "",
    async load() {
      try {
        const settings = await invoke("get_editor_settings", {});
        model.saved = model.template = String(settings?.command_template ?? "");
        model.available = true;
        model.error = "";
      } catch (error) {
        model.available = false;
        model.error = ipcErrorText(error) || "外部エディタ設定を読み込めませんでした";
      }
      return model;
    },
    get dirty() { return model.template.trim() !== model.saved.trim(); },
    /** Saves the template (empty = OS default). Resolves to true, or false with `error` set. */
    async save(template = model.template) {
      const text = String(template ?? "").trim();
      model.template = text;
      try {
        const settings = await invoke("save_editor_settings", { settings: { command_template: text || null } });
        model.saved = model.template = String(settings?.command_template ?? text);
        model.error = "";
        return true;
      } catch (error) {
        model.error = ipcErrorText(error) || "外部エディタ設定を保存できませんでした";
        return false;
      }
    },
    /** Opens the native file picker; resolves to the chosen path or null. */
    async pickExecutable() {
      const path = await invoke("pick_editor_executable", {});
      return path ? String(path) : null;
    },
  };
  return model;
}

/**
 * The 外部エディタ tab of the config dialog. Returns `{ root, input, status, model, browse }`.
 * `invoke` is optional: without it the Browse button uses `editor.pickExecutable`, and it is
 * hidden when neither is available.
 */
export function editorSettingsSection(doc, editor, invoke) {
  const id = "cfg-editor-template";
  const input = el(doc, "input", {
    type: "text", id, class: "cfg-editor-template", autocomplete: "off", spellcheck: "false", style: "flex: 1 1 auto; min-width: 0;",
    placeholder: 'code -g "{file}:{line}:{column}"', "aria-label": "コマンドテンプレート",
  });
  input.value = editor.template;
  const status = el(doc, "p", { class: "cfg-editor-status", role: "status" });
  const setStatus = (text, error = false) => {
    status.textContent = text;
    status.classList.toggle("error", error);
    input.classList.toggle("invalid", error);
  };
  if (!editor.available) setStatus(editor.error, true);
  input.addEventListener("input", () => { editor.template = input.value; setStatus(""); });
  const presets = el(doc, "div", { class: "cfg-editor-presets" }, ...EDITOR_PRESETS.map((preset) => {
    const button = el(doc, "button", { type: "button", class: "ghost", text: preset.label, title: preset.template || "OS の既定のアプリで開く" });
    button.dataset.preset = preset.id;
    button.addEventListener("click", () => { input.value = editor.template = preset.template; setStatus(""); input.focus?.(); });
    return button;
  }));
  const save = el(doc, "button", { type: "button", id: "cfg-editor-save", class: "primary", text: "エディタ設定を保存" });
  save.addEventListener("click", async () => {
    save.disabled = true;
    try {
      const ok = await editor.save(input.value);
      input.value = editor.template;
      setStatus(ok ? "エディタ設定を保存しました" : editor.error, !ok);
    } finally { save.disabled = false; }
  });
  const reset = el(doc, "button", { type: "button", id: "cfg-editor-reset", text: "元に戻す" });
  reset.addEventListener("click", () => { input.value = editor.template = editor.saved; setStatus(""); });
  const pick = typeof invoke === "function"
    ? async () => { const path = await invoke("pick_editor_executable", {}); return path ? String(path) : null; }
    : typeof editor.pickExecutable === "function" ? () => editor.pickExecutable() : null;
  const browse = el(doc, "button", {
    type: "button", id: "cfg-editor-browse", class: "ghost", text: "参照…", title: "エディタの実行ファイルを選択",
  });
  browse.hidden = !pick;
  browse.addEventListener("click", async () => {
    if (!pick) return;
    browse.disabled = true;
    try {
      const path = await pick();
      if (!path) return;
      input.value = editor.template = editorTemplateForExecutable(path, input.value);
      setStatus("");
      input.focus?.();
    } catch (error) {
      setStatus(ipcErrorText(error) || "実行ファイルを選択できませんでした", true);
    } finally { browse.disabled = false; }
  });
  const root = el(doc, "div", { class: "cfg-editor" },
    el(doc, "p", { class: "cfg-desc", text: "警告・エラーの file:line をクリックしたときに開くエディタのコマンドです。空欄なら OS の既定のアプリで開きます（行番号へは移動しません）。" }),
    el(doc, "label", { for: id, class: "cfg-label", text: "コマンドテンプレート" }),
    el(doc, "div", { class: "cfg-editor-row", style: "display: flex; gap: 6px; align-items: center;" }, input, browse),
    presets,
    el(doc, "p", { class: "cfg-editor-hint", text: `使えるプレースホルダ: ${EDITOR_PLACEHOLDERS.join(" ")}` }),
    status,
    el(doc, "div", { class: "cfg-editor-actions" }, save, reset));
  return { root, input, status, model: editor, browse };
}

export async function showConfigDialog({ doc, invoke, onSaved, onError, onOpenUpdate, onCopyDiagReport }) {
  const model = createConfigModel(invoke);
  await model.load();
  const editor = await createEditorSettingsModel(invoke).load();
  let closed = false;
  const m = openModal(doc, "コンフィグ", { wide: true, onClose: () => { closed = true; } });
  m.box.classList.add("config-modal");
  const inputs = new Map();
  const rows = new Map(); // key -> { row, reset, locked }

  const readInput = (f, input) => (f.type === "bool" ? input.checked : input.value);
  const writeInput = (f, input, v) => {
    if (f.type === "bool") input.checked = !!v;
    else if (f.type === "color") input.value = colorToHex(v);
    else input.value = v ?? "";
  };
  const refreshRow = (key) => {
    const r = rows.get(key);
    if (!r) return;
    r.row.classList.toggle("changed", model.isChanged(key));
    r.reset.hidden = r.locked || !model.differsFromDefault(key);
  };
  const defaultText = (f) => {
    const def = model.defaultOf(f.key);
    if (def === undefined) return "";
    if (f.type === "color") return colorToHex(def);
    if (f.type === "bool") return def ? "ON" : "OFF";
    return String(def);
  };

  const buildRow = (f) => {
    const locked = model.isFixed(f);
    const id = `cfg-${f.key}`;
    let input;
    if (f.type === "bool") input = el(doc, "input", { type: "checkbox", id });
    else if (f.type === "int") input = el(doc, "input", { type: "number", id });
    else if (f.type === "color") input = el(doc, "input", { type: "color", id });
    else if (f.type === "enum") {
      input = el(doc, "select", { id });
      for (const o of f.options) input.appendChild(el(doc, "option", { value: o, text: o }));
    } else input = el(doc, "input", { type: "text", id });
    writeInput(f, input, model.get(f.key));
    if (locked) { input.disabled = true; input.title = "_fixed.config で固定されています"; }
    input.addEventListener("change", () => {
      if (!model.set(f.key, readInput(f, input))) input.classList.add("invalid"); else input.classList.remove("invalid");
      refreshRow(f.key);
    });
    inputs.set(f.key, input);
    const title = el(doc, "label", { for: id, class: "cfg-label" + (locked ? " locked" : "") }, f.label);
    if (locked) title.appendChild(el(doc, "span", { class: "lock", text: " 🔒", title: "_fixed.config で固定されています" }));
    const meta = el(doc, "div", { class: "cfg-meta" }, el(doc, "code", { class: "cfg-code", text: f.code }));
    if (f.desc) meta.appendChild(el(doc, "span", { class: "cfg-desc", text: f.desc }));
    const reset = el(doc, "button", {
      type: "button", class: "cfg-reset", text: "↺", title: `既定値に戻す（${defaultText(f)}）`, "aria-label": `${f.label}を既定値に戻す`,
      onclick: () => {
        if (model.resetToDefault(f.key)) { writeInput(f, input, model.get(f.key)); input.classList.remove("invalid"); refreshRow(f.key); }
      },
    });
    const row = el(doc, "div", { class: "cfg-row" + (f.type === "bool" ? " bool" : "") },
      el(doc, "div", { class: "cfg-text" }, title, meta), el(doc, "div", { class: "cfg-control" }, input, reset));
    rows.set(f.key, { row, reset, locked });
    refreshRow(f.key);
    return row;
  };

  const defs = CONFIG_TABS.map((tab) => {
    const content = el(doc, "div", { class: "cfg-grid" });
    for (const f of tab.fields) content.appendChild(buildRow(f));
    return { title: tab.title, content };
  });
  const editorUi = editorSettingsSection(doc, editor, invoke);
  defs.push({ title: "外部エディタ", content: editorUi.root });

  const search = el(doc, "input", {
    type: "search", class: "cfg-search", id: "cfg-search", autocomplete: "off", spellcheck: "false",
    placeholder: "設定を検索（名前・説明・emuera.config のキー）",
  });
  const empty = el(doc, "p", { class: "cfg-empty", text: "一致する設定がありません。" });
  empty.hidden = true;
  const tabsUi = tabs(doc, defs);
  const applyFilter = () => {
    const q = search.value;
    const searching = q.trim() !== "";
    // While searching, every tab pane is shown at once so hits from all tabs are visible.
    tabsUi.root.classList.toggle("searching", searching);
    let hits = 0;
    for (const f of CONFIG_FIELDS) {
      const on = fieldMatches(f, q);
      rows.get(f.key).row.hidden = !on;
      if (on) hits++;
    }
    const editorHit = /エディタ|editor|template|テンプレート/i.test(q);
    editorUi.root.hidden = searching && !editorHit;
    if (editorHit) hits++;
    empty.hidden = !searching || hits > 0;
  };
  search.addEventListener("input", applyFilter);
  search.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && search.value) { e.stopPropagation(); search.value = ""; applyFilter(); }
  });
  m.body.append(el(doc, "div", { class: "cfg-toolbar" }, search), tabsUi.root, empty);

  let saving = false;
  let saveBtn;
  let saveRebootBtn;
  const act = async (reboot) => {
    if (saving || closed) return;
    saving = true;
    if (saveBtn) saveBtn.disabled = true;
    if (saveRebootBtn) saveRebootBtn.disabled = true;
    try {
      const snap = await model.save(reboot);
      if (closed) return;
      m.close();
      onSaved?.(snap, reboot);
    } catch (e) {
      if (!closed) onError?.(e);
    } finally {
      saving = false;
      if (saveBtn) saveBtn.disabled = false;
      if (saveRebootBtn) saveRebootBtn.disabled = false;
    }
  };
  const resetAll = el(doc, "button", {
    type: "button", id: "cfg-reset-all", class: "ghost", text: "すべて既定値に戻す",
    onclick: () => {
      for (const key of model.resetAllToDefault()) {
        const f = CONFIG_FIELDS.find((x) => x.key === key);
        writeInput(f, inputs.get(key), model.get(key));
        inputs.get(key).classList.remove("invalid");
        refreshRow(key);
      }
    },
  });
  resetAll.disabled = !model.hasDefaults;
  const footLeft = [resetAll];
  if (onOpenUpdate) {
    footLeft.push(el(doc, "button", {
      type: "button",
      id: "cfg-open-update",
      class: "ghost",
      text: "アップデートを確認…",
      onclick: () => onOpenUpdate(),
    }));
  }
  if (onCopyDiagReport) {
    footLeft.push(el(doc, "button", {
      type: "button",
      id: "cfg-copy-diag-report",
      class: "ghost",
      text: "診断レポートをコピー",
      onclick: () => onCopyDiagReport(),
    }));
  }
  m.foot.append(
    ...footLeft,
    el(doc, "span", { class: "spacer" }),
    el(doc, "button", { type: "button", id: "cfg-cancel", text: "キャンセル", onclick: m.close }),
    (saveBtn = el(doc, "button", { type: "button", id: "cfg-save", text: "保存 (適用のみ)", onclick: () => act(false) })),
    (saveRebootBtn = el(doc, "button", { type: "button", id: "cfg-save-reboot", class: "primary", text: "保存して再起動", onclick: () => act(true) })),
  );
  search.focus?.();
  return { model, modal: m, inputs, editor: editorUi };
}
