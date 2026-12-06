// dialogs.mjs — Config / Debug / Clipboard / Macro dialogs.
// Each dialog = a pure model (testable in Node with a mocked `invoke`) + a DOM builder taking `doc`.

import { callWithRemoteConfirm, isLoopbackUrl, nextRequestId, LLM_PROFILE_KEYS, LLM_PROFILE_LABELS, LLM_TRANSLATE_LANGS } from "./ui.mjs";
import { MAX_GROUP, MAX_FKEY } from "./macros.mjs";

// ------------------------------------------------------------------ Config schema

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

// ------------------------------------------------------------------ Debug model

export function createDebugModel(invoke) {
  const m = {
    enabled: false,
    watches: [], // [{expr, value}]
    trace: "",
    consoleLog: "",
    lastCommand: null,
    async refresh() {
      const res = await invoke("get_debug_state", { watch_exprs: m.watches.map((w) => w.expr) });
      m.enabled = !!res.enabled;
      m.trace = res.trace ?? "";
      m.consoleLog = res.console_log ?? "";
      const byExpr = new Map((res.watches ?? []).map((w) => [w.expr, w.value]));
      m.watches = m.watches.map((w) => ({ expr: w.expr, value: byExpr.get(w.expr) ?? "" }));
      return m;
    },
    addWatch(expr) {
      const e = String(expr).trim();
      if (!e) return false;
      m.watches.push({ expr: e, value: "" });
      return true;
    },
    editWatch(index, expr) {
      const e = String(expr).trim();
      if (!m.watches[index] || !e) return false;
      m.watches[index] = { expr: e, value: "" };
      return true;
    },
    removeWatch(index) {
      if (!m.watches[index]) return false;
      m.watches.splice(index, 1);
      return true;
    },
    async loadWatchList() {
      const exprs = await invoke("load_watch_list", {});
      m.watches = (exprs ?? []).map((expr) => ({ expr, value: "" }));
      return m.watches;
    },
    async saveWatchList() {
      return invoke("save_watch_list", { exprs: m.watches.map((w) => w.expr) });
    },
    async runCommand(command) {
      const res = await invoke("run_debug_command", { command, output_debug_console: true });
      m.lastCommand = res;
      if (res.debug_console_log != null) m.consoleLog = res.debug_console_log;
      return res;
    },
  };
  return m;
}

// ------------------------------------------------------------------ Clipboard / Macro models

export function createClipboardModel(invoke, writeClipboard) {
  const m = {
    text: "",
    async load() { m.text = (await invoke("get_plain_log", {})) ?? ""; return m.text; },
    async copy() { await writeClipboard(m.text); return true; },
  };
  return m;
}

// ------------------------------------------------------------------ DOM helpers

function el(doc, tag, props = {}, ...kids) {
  const e = doc.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k === "class") e.className = v;
    else if (k === "text") e.textContent = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v === true) e.setAttribute(k, "");
    else if (v !== false && v != null) e.setAttribute(k, v);
  }
  for (const kid of kids) if (kid) e.appendChild(typeof kid === "string" ? doc.createTextNode(kid) : kid);
  return e;
}

export function openModal(doc, title, { wide = false, onClose } = {}) {
  const overlay = el(doc, "div", { class: "modal-overlay" });
  const box = el(doc, "div", { class: "modal" + (wide ? " wide" : ""), role: "dialog", "aria-modal": "true" });
  const head = el(doc, "div", { class: "modal-head" }, el(doc, "span", { text: title }));
  const body = el(doc, "div", { class: "modal-body" });
  const foot = el(doc, "div", { class: "modal-foot" });
  const close = () => { onClose?.(); overlay.remove(); };
  head.appendChild(el(doc, "button", { class: "x", type: "button", text: "×", onclick: close, "aria-label": "閉じる" }));
  box.append(head, body, foot);
  overlay.appendChild(box);
  overlay.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.stopPropagation(); close(); } });
  doc.body.appendChild(overlay);
  return { overlay, box, body, foot, close };
}

function tabs(doc, defs) {
  const bar = el(doc, "div", { class: "tabs", role: "tablist" });
  const panes = el(doc, "div", { class: "tab-panes" });
  const btns = [];
  const els = [];
  defs.forEach((d, i) => {
    const b = el(doc, "button", { type: "button", class: "tab", role: "tab", text: d.title });
    const p = el(doc, "div", { class: "tab-pane", role: "tabpanel" });
    p.appendChild(d.content);
    const sel = () => {
      btns.forEach((x, j) => { x.classList.toggle("active", j === i); els[j].hidden = j !== i; });
      d.onShow?.();
    };
    b.addEventListener("click", sel);
    btns.push(b); els.push(p);
    bar.appendChild(b); panes.appendChild(p);
  });
  const root = el(doc, "div", { class: "tabs-root" }, bar, panes);
  const select = (i) => { btns[i].click(); };
  select(0);
  return { root, select };
}

// ------------------------------------------------------------------ ConfigDialog

export async function showConfigDialog({ doc, invoke, onSaved, onError, onOpenUpdate }) {
  const model = createConfigModel(invoke);
  await model.load();
  const m = openModal(doc, "コンフィグ", { wide: true });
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
    empty.hidden = !searching || hits > 0;
  };
  search.addEventListener("input", applyFilter);
  search.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && search.value) { e.stopPropagation(); search.value = ""; applyFilter(); }
  });
  m.body.append(el(doc, "div", { class: "cfg-toolbar" }, search), tabsUi.root, empty);

  const act = async (reboot) => {
    try {
      const snap = await model.save(reboot);
      m.close();
      onSaved?.(snap, reboot);
    } catch (e) { onError?.(e); }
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
  m.foot.append(
    ...footLeft,
    el(doc, "span", { class: "spacer" }),
    el(doc, "button", { type: "button", id: "cfg-cancel", text: "キャンセル", onclick: m.close }),
    el(doc, "button", { type: "button", id: "cfg-save", text: "保存 (適用のみ)", onclick: () => act(false) }),
    el(doc, "button", { type: "button", id: "cfg-save-reboot", class: "primary", text: "保存して再起動", onclick: () => act(true) }),
  );
  search.focus?.();
  return { model, modal: m, inputs };
}

// ------------------------------------------------------------------ DebugDialog

function aiPrompt(doc, { id, label, action, request, render, onError }) {
  let active;
  const input = el(doc, "input", { id, type: "text", placeholder: label, "aria-label": label });
  const status = el(doc, "p", { role: "status" });
  const results = el(doc, "div", { class: "ai-details" });
  const cancel = () => {
    if (!active) return;
    active.abort();
    active = undefined;
    stop.disabled = true;
    status.textContent = "中断しました";
  };
  const stop = el(doc, "button", { type: "button", text: "中断", disabled: true, onclick: cancel });
  const run = async () => {
    const goal = input.value.trim();
    if (!goal) return;
    cancel();
    const abort = new AbortController();
    active = abort;
    results.replaceChildren();
    status.textContent = "実行中";
    stop.disabled = false;
    try {
      const result = await request(goal, abort.signal);
      if (abort.signal.aborted) return;
      if (!result || result.cancelled) { status.textContent = "中断しました"; return; }
      if (result.blocked_remote) throw new Error("ローカル限定設定により外部送信をブロックしました");
      if (!result.ok) throw new Error(result.error ?? "AI リクエストに失敗しました");
      render(results, result.data);
      status.textContent = "完了";
    } catch (e) {
      if (!abort.signal.aborted) { status.textContent = String(e.message ?? e); onError?.(e); }
    } finally {
      if (active === abort) { active = undefined; stop.disabled = true; }
    }
  };
  const root = el(doc, "section", {}, el(doc, "div", { class: "row ai-prompt" }, input,
    el(doc, "button", { type: "button", text: action, onclick: run }), stop), status, results);
  return { root, cancel };
}

export function showDebugDialog({ doc, invoke, invokeAi, onError }) {
  const model = createDebugModel(invoke);
  const m = openModal(doc, "デバッグウィンドウ", { wide: true, onClose: () => {
    watchAi.cancel();
    traceAi.cancel();
    traceRead++;
  } });
  const requestAi = invokeAi ?? (async (command, args) => {
    const result = await invoke(command, { ...args, request_id: nextRequestId(command), allow_remote: false });
    return typeof result?.ok === "boolean" ? result : { ok: true, data: result };
  });
  const guard = (f) => async (...a) => { try { await f(...a); } catch (e) { onError?.(e); } };

  const tbody = el(doc, "tbody");
  const drawWatch = () => {
    tbody.replaceChildren();
    model.watches.forEach((w, i) => {
      const exprIn = el(doc, "input", { type: "text", value: w.expr, class: "w-expr" });
      exprIn.addEventListener("change", () => { model.editWatch(i, exprIn.value); drawWatch(); });
      tbody.appendChild(el(doc, "tr", {}, el(doc, "td", {}, exprIn), el(doc, "td", { class: "w-val", text: w.value }),
        el(doc, "td", {}, el(doc, "button", { type: "button", text: "削除", onclick: () => { model.removeWatch(i); drawWatch(); } }))));
    });
  };
  const newExpr = el(doc, "input", { type: "text", placeholder: "式 (例: FLAG:0)", id: "dbg-new-expr" });
  const refresh = guard(async () => { await model.refresh(); drawWatch(); traceEl.textContent = model.trace; consoleEl.textContent = model.consoleLog; });
  const watchPane = el(doc, "div", {},
    el(doc, "div", { class: "row" }, newExpr,
      el(doc, "button", { type: "button", text: "追加", onclick: () => { if (model.addWatch(newExpr.value)) { newExpr.value = ""; drawWatch(); refresh(); } } }),
      el(doc, "button", { type: "button", text: "更新", onclick: refresh }),
      el(doc, "button", { type: "button", text: "ウォッチ読込", onclick: guard(async () => { await model.loadWatchList(); drawWatch(); await refresh(); }) }),
      el(doc, "button", { type: "button", text: "ウォッチ保存", onclick: guard(() => model.saveWatchList()) })),
    el(doc, "table", { class: "watch" }, el(doc, "thead", {}, el(doc, "tr", {}, el(doc, "th", { text: "式" }), el(doc, "th", { text: "値" }), el(doc, "th"))), tbody));
  const traceEl = el(doc, "pre", { class: "logbox", id: "dbg-trace" });
  const consoleEl = el(doc, "pre", { class: "logbox", id: "dbg-console" });
  const cmdIn = el(doc, "input", { type: "text", id: "dbg-cmd", placeholder: "デバッグコマンド" });
  const runCmd = guard(async () => {
    const c = cmdIn.value.trim();
    if (!c) return;
    const res = await model.runCommand(c);
    cmdIn.value = "";
    consoleEl.textContent = model.consoleLog;
    if (res.message) consoleEl.textContent += `\n${res.message}`;
    onError && !res.ok && res.message && onError(new Error(res.message));
  });
  cmdIn.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) runCmd(); });
  const consolePane = el(doc, "div", {}, consoleEl, el(doc, "div", { class: "row" }, cmdIn, el(doc, "button", { type: "button", text: "実行", onclick: runCmd })));
  const watchItem = (w, action) => el(doc, "li", {},
    el(doc, "code", { text: w.expr }),
    w.label && el(doc, "strong", { text: w.label }),
    w.reason && el(doc, "span", { text: w.reason }),
    el(doc, "span", { text: w.valid ? String(w.preview_value ?? "—") : `無効: ${w.validation_error ?? ""}` }),
    el(doc, "button", { type: "button", text: action, disabled: !w.valid,
      onclick: () => { if (w.valid && model.addWatch(w.expr)) { drawWatch(); return refresh(); } } }));
  const watchAi = aiPrompt(doc, {
    id: "dbg-ai-goal", label: "監視したい変数", action: "AI 提案", onError,
    request: (goal, signal) => requestAi("suggest_debug_watches", { goal }, { signal }),
    render: (out, data) => out.append(el(doc, "p", { text: data.summary }),
      el(doc, "ul", {}, ...(data.suggestions ?? []).map((w) => watchItem(w, "追加")))),
  });
  watchPane.prepend(watchAi.root);
  const traceAi = aiPrompt(doc, {
    id: "dbg-trace-question", label: "トレースについての質問", action: "AI 原因分析", onError,
    request: (question, signal) => requestAi("analyze_debug_trace",
      { question, watch_exprs: model.watches.map((w) => w.expr) }, { signal }),
    render: (out, data) => out.append(el(doc, "p", { text: data.summary }),
      el(doc, "ul", {}, ...(data.hypotheses ?? []).map((h) => el(doc, "li", {},
        el(doc, "strong", { text: h.cause }), el(doc, "span", { text: `確信度: ${h.confidence}` }),
        el(doc, "span", { text: h.evidence })))),
      el(doc, "ul", {}, ...(data.cautions ?? []).map((c) => el(doc, "li", { text: c }))),
      el(doc, "ul", {}, ...(data.suggested_watches ?? []).map((w) => watchItem(w, "ウォッチに追加")))),
  });
  const llmRows = el(doc, "ul", { class: "ai-details", role: "status" });
  let traceRead = 0;
  const readTraces = guard(async () => {
    const read = ++traceRead;
    const entries = await invoke("get_llm_traces", {});
    if (read !== traceRead) return;
    llmRows.replaceChildren(...entries.map((t) => el(doc, "li", {},
      el(doc, "strong", { text: [t.feature, t.profile, t.model, `${t.elapsed_ms} ms`].join(" / ") }),
      el(doc, "span", { class: "ai-origin", text: t.is_remote ? "リモート" : "ローカル" }),
      t.fallback_reason && el(doc, "p", { text: t.fallback_reason }),
      t.error && el(doc, "p", { text: t.error }),
      el(doc, "details", {}, el(doc, "summary", { text: "詳細" }),
        ...[["プロンプト要約", t.prompt_summary], ["生の応答", t.raw_snippet], ["検証済みの応答", t.validated_snippet]]
          .map(([label, value]) => el(doc, "div", {}, el(doc, "strong", { text: label }),
            el(doc, "pre", { class: "logbox", text: value ?? "" })))))));
    if (!entries.length) llmRows.textContent = "LLM トレースはありません";
  });
  m.body.appendChild(tabs(doc, [
    { title: "変数ウォッチ", content: watchPane, onShow: refresh },
    { title: "トレース", content: el(doc, "div", {}, traceAi.root, traceEl), onShow: refresh },
    { title: "コンソール", content: consolePane, onShow: refresh },
    { title: "LLM トレース", content: el(doc, "div", {}, el(doc, "button",
      { type: "button", text: "更新", onclick: readTraces }), llmRows), onShow: readTraces },
  ]).root);
  m.foot.append(el(doc, "button", { type: "button", text: "閉じる", onclick: m.close }));
  return { model, modal: m };
}

// ------------------------------------------------------------------ ClipboardDialog

export async function showClipboardDialog({ doc, invoke, writeClipboard, onError }) {
  const model = createClipboardModel(invoke, writeClipboard ?? ((t) => doc.defaultView?.navigator?.clipboard?.writeText(t)));
  await model.load();
  const m = openModal(doc, "ログのコピー", { wide: true });
  const ta = el(doc, "textarea", { readonly: true, class: "clip-text", id: "clip-text" });
  ta.value = model.text;
  m.body.appendChild(ta);
  m.foot.append(
    el(doc, "button", { type: "button", id: "clip-copy", text: "クリップボードにコピー", onclick: async () => { try { await model.copy(); } catch (e) { onError?.(e); } } }),
    el(doc, "button", { type: "button", text: "閉じる", onclick: m.close }),
  );
  ta.scrollTop = ta.scrollHeight;
  return { model, modal: m };
}

// ------------------------------------------------------------------ MacroDialog

export function showMacroDialog({ doc, macros, invokeAi, onError }) {
  const m = openModal(doc, "キーボードマクロ", { onClose: () => draft?.cancel() });
  const sel = el(doc, "select", { id: "macro-group" });
  const rows = el(doc, "div", { class: "macro-rows" });
  const draw = () => {
    sel.replaceChildren();
    for (let g = 0; g < MAX_GROUP; g++) {
      const o = el(doc, "option", { value: String(g), text: `${g}: ${macros.groups[g] ?? ""}` });
      if (g === macros.activeGroup) o.selected = true;
      sel.appendChild(o);
    }
    rows.replaceChildren();
    for (let f = 0; f < MAX_FKEY; f++) {
      const input = el(doc, "input", { type: "text", value: macros.getMacro(f), "data-fkey": String(f) });
      input.addEventListener("change", async () => { try { await macros.setMacro(f, input.value); } catch (e) { onError?.(e); } });
      rows.appendChild(el(doc, "label", { class: "macro-row" }, el(doc, "span", { text: `F${f + 1}` }), input));
    }
  };
  sel.addEventListener("change", () => { macros.setActiveGroup(Number(sel.value)); draw(); });
  draw();
  const draft = invokeAi && aiPrompt(doc, {
    id: "macro-ai-goal", label: "マクロで行いたい操作", action: "AI 下書き", onError,
    request: (goal, signal) => invokeAi("draft_key_macro", { goal }, { signal }),
    render: (out, data) => {
      const key = el(doc, "select", { "aria-label": "反映先のキー" },
        ...Array.from({ length: MAX_FKEY }, (_, f) => el(doc, "option", { value: String(f), text: `F${f + 1}` })));
      const apply = el(doc, "button", { type: "button", text: "キーに反映", onclick: async () => {
        apply.disabled = true;
        try { await macros.setMacro(Number(key.value), data.sequence); draw(); }
        catch (e) { onError?.(e); }
        finally { apply.disabled = false; }
      } });
      out.append(el(doc, "p", { text: data.summary }), el(doc, "pre", { class: "logbox", text: data.sequence }),
        el(doc, "p", { text: data.explanation }),
        el(doc, "ul", {}, ...(data.cautions ?? []).map((c) => el(doc, "li", { text: c }))), key, apply);
    },
  });
  m.body.append(el(doc, "div", { class: "row" }, el(doc, "span", { text: "グループ: " }), sel), rows);
  if (draft) m.body.prepend(draft.root);
  m.foot.append(el(doc, "button", { type: "button", text: "閉じる", onclick: m.close }));
  return { modal: m, redraw: draw };
}

// ------------------------------------------------------------------ LlmDialog

export const LLM_PRESETS = [
  { id: "lmstudio", label: "LM Studio", base_url: "http://localhost:1234/v1", api_key: "", reasoning_effort: "none" },
  { id: "openai", label: "OpenAI", base_url: "https://api.openai.com/v1", api_key: null, reasoning_effort: null },
];

const PROFILE_FIELDS = ["base_url", "api_key", "model", "reasoning_effort",
  "temperature", "max_tokens", "timeout_secs", "system_prompt"];

function isLlmEndpoint(raw) {
  try {
    return ["http:", "https:"].includes(new URL(raw).protocol);
  } catch {
    return false;
  }
}

function setLlmField(target, key, raw) {
  switch (key) {
    case "remote_policy":
      if (!["local_only", "confirm_remote", "allow_remote"].includes(raw)) return false;
      target.remote_policy = raw;
      return true;
    case "mask_sensitive":
    case "warmup_on_load":
    case "enabled":
      target[key] = !!raw;
      return true;
    case "translate_lang":
      if (!LLM_TRANSLATE_LANGS.some(([code]) => code === raw)) return false;
      target.translate_lang = raw;
      return true;
    case "base_url":
    case "api_key":
    case "model":
    case "system_prompt":
      target[key] = String(raw ?? "");
      return true;
    case "reasoning_effort": {
      const v = raw === "" || raw == null ? null : String(raw);
      if (v !== null && !["none", "low", "medium", "high"].includes(v)) return false;
      target.reasoning_effort = v;
      return true;
    }
    case "temperature": {
      if (raw === "" || raw == null) { target.temperature = null; return true; }
      const n = Number(String(raw).trim());
      if (!Number.isFinite(n) || n < 0 || n > 2) return false;
      target.temperature = n;
      return true;
    }
    case "max_tokens": {
      if (raw === "" || raw == null) { target.max_tokens = null; return true; }
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 1) return false;
      target.max_tokens = n;
      return true;
    }
    case "timeout_secs": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 1 || n > 600) return false;
      target.timeout_secs = n;
      return true;
    }
    default:
      return false;
  }
}

export const DEFAULT_COMFYUI_CONFIG = {
  enabled: false,
  base_url: "http://127.0.0.1:8188",
  api_key: "",
  timeout_secs: 180,
  workflow_json: "",
  loader_mode: "checkpoint",
  checkpoint: "",
  unet_name: "",
  unet_weight_dtype: "default",
  clip_name: "",
  clip_name2: "",
  clip_type: "",
  vae_name: "",
  latent_type: "standard",
  sampler_name: "euler",
  scheduler: "normal",
  default_negative: "lowres, bad anatomy, bad hands, text, error, watermark, blurry",
  style_prefix: "",
  prompt_style: "auto",
  width: 768,
  height: 1024,
  steps: 20,
  cfg: 7.0,
  free_vram_after: false,
  remote_policy: "local_only",
};

const DEFAULT_SINGLE_CLIP_TYPES = [
  "stable_diffusion", "stable_cascade", "sd3", "stable_audio", "mochi",
  "ltxv", "pixart", "cosmos", "lumina2", "wan", "hidream", "chroma",
  "ace", "omnigen2", "qwen_image", "hunyuan_image",
];

const DEFAULT_DUAL_CLIP_TYPES = [
  "sdxl", "sd3", "flux", "hunyuan_video", "hidream", "hunyuan_image", "hunyuan_video_15",
];

const EMPTY_COMFY_CATALOG = {
  checkpoints: [], unets: [], unet_weight_dtypes: [], clips: [],
  clip_types: [], dual_clip_types: [], vaes: [], samplers: [], schedulers: [],
};

function applyComfyField(target, key, raw) {
  switch (key) {
    case "enabled":
    case "free_vram_after":
      target[key] = !!raw;
      return true;
    case "remote_policy":
      if (!["local_only", "confirm_remote", "allow_remote"].includes(raw)) return false;
      target.remote_policy = raw;
      return true;
    case "loader_mode":
      if (!["checkpoint", "unet"].includes(raw)) return false;
      target.loader_mode = raw;
      return true;
    case "unet_weight_dtype":
      if (!["default", "fp8_e4m3fn", "fp8_e4m3fn_fast", "fp8_e5m2"].includes(raw)) return false;
      target.unet_weight_dtype = raw;
      return true;
    case "latent_type":
      if (!["standard", "sd3"].includes(raw)) return false;
      target.latent_type = raw;
      return true;
    case "prompt_style":
      if (!["auto", "tags", "mixed", "natural"].includes(raw)) return false;
      target.prompt_style = raw;
      return true;
    case "base_url": {
      const v = String(raw ?? "").trim();
      if (!isLlmEndpoint(v)) return false;
      target.base_url = v;
      return true;
    }
    case "api_key":
    case "checkpoint":
    case "unet_name":
    case "clip_name":
    case "clip_name2":
    case "clip_type":
    case "vae_name":
    case "sampler_name":
    case "scheduler":
    case "style_prefix":
    case "default_negative":
      target[key] = String(raw ?? "");
      return true;
    case "width":
    case "height": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 64 || n > 4096) return false;
      target[key] = n;
      return true;
    }
    case "steps": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 1 || n > 150) return false;
      target.steps = n;
      return true;
    }
    case "cfg": {
      const n = Number(String(raw).trim());
      if (!Number.isFinite(n) || n < 0 || n > 30) return false;
      target.cfg = n;
      return true;
    }
    case "timeout_secs": {
      const n = Number(String(raw).trim());
      if (!Number.isInteger(n) || n < 5 || n > 600) return false;
      target.timeout_secs = n;
      return true;
    }
    case "workflow_json": {
      const s = String(raw ?? "");
      if (s.trim() === "") {
        target.workflow_json = "";
        return true;
      }
      try {
        const substituted = s.replace(/\{\{(?:seed|width|height|steps|cfg)\}\}/g, "1");
        const parsed = JSON.parse(substituted);
        if (!parsed || Array.isArray(parsed) || typeof parsed !== "object") return false;
        target.workflow_json = s;
        return true;
      } catch {
        return false;
      }
    }
    default:
      return false;
  }
}

export function showRemoteConfirmDialog({ doc, endpoint, preview, signal }) {
  if (signal?.aborted) return Promise.resolve(false);
  return new Promise((resolve) => {
    const m = openModal(doc, "外部サービスへの送信確認");
    const finish = (allowed) => {
      doc.removeEventListener("keydown", escape, true);
      signal?.removeEventListener("abort", abort);
      m.close();
      resolve(allowed);
    };
    const abort = () => finish(false);
    const escape = (e) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      finish(false);
    };
    doc.addEventListener("keydown", escape, true);
    signal?.addEventListener("abort", abort, { once: true });
    m.box.querySelector(".modal-head button").addEventListener("click", abort);
    m.body.append(
      el(doc, "p", { text: "送信先 " + endpoint }),
      el(doc, "p", { text: "Era のログや警告には個人情報や成人向けの内容が含まれることがあります。送信前に内容を確認してください。" }),
      el(doc, "pre", { class: "ai-result", text: preview }),
    );
    m.foot.append(
      el(doc, "button", { type: "button", text: "キャンセル", onclick: abort }),
      el(doc, "button", { type: "button", text: "今回のみ送信する", onclick: () => finish(true) }),
    );
    m.box.addEventListener("mousedown", (e) => {
      if (e.target.closest("button")) e.preventDefault();
    });
  });
}

function unwrapLlmOutcome(result) {
  if (result?.blocked_remote) throw new Error("ローカル限定設定により外部通信をブロックしました");
  if (result?.needs_confirmation) throw new Error("外部送信の確認が必要です");
  if (result && Object.hasOwn(result, "data")) {
    if (!result.ok) throw new Error(result.error ?? "LLM リクエストが中断されました");
    return result.data;
  }
  return result;
}

export function createLlmModel(invoke, confirmRemote) {
  function connectionRequest(command, args, allowRemote) {
    return callWithRemoteConfirm(
      (payload) => invoke(command, payload),
      (approved, confirm_token) => ({ ...args, ...((approved || allowRemote) && { allow_remote: true }),
        ...(confirm_token && { confirm_token }) }),
      { confirmRemote },
    );
  }

  let original = null;
  let draft = null;
  const model = {
    models: [],
    comfyCheckpoints: [],
    comfyCatalog: null,
    lastTest: null,
    lastComfyTest: null,
    busy: false,
    get config() { return draft; },
    get dirty() { return JSON.stringify(original) !== JSON.stringify(draft); },
    comfyDraft() {
      return { ...DEFAULT_COMFYUI_CONFIG, ...(draft?.comfyui ?? {}) };
    },
    async load() {
      const cfg = await invoke("get_llm_config", {});
      original = JSON.parse(JSON.stringify(cfg));
      draft = JSON.parse(JSON.stringify(cfg));
      model.lastTest = null;
      model.lastComfyTest = null;
      return model;
    },
    set(key, raw) {
      if (!draft) return false;
      return setLlmField(draft, key, raw);
    },
    setComfyField(key, raw) {
      if (!draft) return false;
      const next = { ...DEFAULT_COMFYUI_CONFIG, ...(draft.comfyui ?? {}) };
      if (!applyComfyField(next, key, raw)) return false;
      draft.comfyui = next;
      return true;
    },
    setProfileField(profileKey, field, raw) {
      if (!draft || !LLM_PROFILE_KEYS.includes(profileKey) || !PROFILE_FIELDS.includes(field)) return false;
      const profile = { ...draft.profiles?.[profileKey] };
      if (raw == null || String(raw).trim() === "") {
        delete profile[field];
      } else if (field === "base_url" && !isLlmEndpoint(raw)) {
        return false;
      } else if (!setLlmField(profile, field, raw)) {
        return false;
      }
      if (Object.keys(profile).some((key) => profile[key] != null)) {
        (draft.profiles ??= {})[profileKey] = profile;
      } else {
        model.clearProfile(profileKey);
      }
      return true;
    },
    clearProfile(profileKey) {
      if (!draft || !LLM_PROFILE_KEYS.includes(profileKey)) return false;
      if (draft.profiles) {
        delete draft.profiles[profileKey];
        if (!Object.keys(draft.profiles).length && original.profiles == null) {
          if (Object.hasOwn(original, "profiles")) draft.profiles = original.profiles;
          else delete draft.profiles;
        }
      }
      return true;
    },
    applyPreset(id) {
      const preset = LLM_PRESETS.find((p) => p.id === id);
      if (!preset || !draft) return false;
      draft.base_url = preset.base_url;
      if (preset.api_key != null) draft.api_key = preset.api_key;
      draft.reasoning_effort = preset.reasoning_effort;
      return true;
    },
    reset() {
      if (!original) return;
      draft = JSON.parse(JSON.stringify(original));
      model.lastTest = null;
      model.lastComfyTest = null;
    },
    async fetchModels(allowRemote = false) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      model.busy = true;
      try {
        const list = await connectionRequest("list_llm_models", { config: structuredClone(draft) }, allowRemote);
        if (list === null) return null;
        const data = unwrapLlmOutcome(list);
        model.models = Array.isArray(data) ? data : [];
        return model.models;
      } finally {
        model.busy = false;
      }
    },
    async testConnection(prompt = "", allowRemote = false) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      model.busy = true;
      try {
        const res = await connectionRequest("test_llm_connection", {
          config: structuredClone(draft),
          prompt: String(prompt ?? "").trim() || null,
        }, allowRemote);
        if (res === null) return null;
        model.lastTest = unwrapLlmOutcome(res);
        return model.lastTest;
      } finally {
        model.busy = false;
      }
    },
    async fetchComfyCheckpoints(allowRemote = false) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      model.busy = true;
      try {
        const res = await connectionRequest("list_comfyui_checkpoints", { config: model.comfyDraft() }, allowRemote);
        if (res === null) return null;
        const data = unwrapLlmOutcome(res);
        model.comfyCheckpoints = Array.isArray(data) ? data : [];
        return model.comfyCheckpoints;
      } finally {
        model.busy = false;
      }
    },
    async fetchComfyModels(allowRemote = false) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      model.busy = true;
      try {
        const res = await connectionRequest("list_comfyui_models", { config: model.comfyDraft() }, allowRemote);
        if (res === null) return null;
        const data = unwrapLlmOutcome(res);
        model.comfyCatalog = data && typeof data === "object" ? data : { ...EMPTY_COMFY_CATALOG };
        model.comfyCheckpoints = Array.isArray(model.comfyCatalog.checkpoints)
          ? model.comfyCatalog.checkpoints
          : [];
        return model.comfyCatalog;
      } finally {
        model.busy = false;
      }
    },
    async suggestComfyPreset(loaderMode, modelName) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      return invoke("suggest_comfyui_preset", {
        loader_mode: loaderMode ?? "checkpoint",
        model_name: String(modelName ?? ""),
        catalog: model.comfyCatalog ?? EMPTY_COMFY_CATALOG,
      });
    },
    applyComfySuggestion(suggestion) {
      if (!draft || !suggestion?.matched) return false;
      let changed = true;
      for (const [key, val] of [
        ["loader_mode", suggestion.loader_mode],
        ["unet_weight_dtype", suggestion.unet_weight_dtype ?? "default"],
        ["clip_name", suggestion.clip_name ?? ""],
        ["clip_name2", suggestion.clip_name2 ?? ""],
        ["clip_type", suggestion.clip_type ?? ""],
        ["vae_name", suggestion.vae_name ?? ""],
        ["latent_type", suggestion.latent_type ?? "standard"],
        ["sampler_name", suggestion.sampler_name ?? "euler"],
        ["scheduler", suggestion.scheduler ?? "normal"],
      ]) {
        if (val != null) changed = model.setComfyField(key, val) && changed;
      }
      if (suggestion.steps != null) changed = model.setComfyField("steps", suggestion.steps) && changed;
      if (suggestion.cfg != null) changed = model.setComfyField("cfg", suggestion.cfg) && changed;
      return changed;
    },
    async testComfyConnection(allowRemote = false) {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      model.busy = true;
      try {
        const res = await connectionRequest("test_comfyui_connection", { config: model.comfyDraft() }, allowRemote);
        if (res === null) return null;
        model.lastComfyTest = unwrapLlmOutcome(res);
        return model.lastComfyTest;
      } finally {
        model.busy = false;
      }
    },
    async save() {
      if (!draft) throw new Error("LLM設定が読み込まれていません");
      const saved = await invoke("save_llm_config", { config: draft });
      original = JSON.parse(JSON.stringify(saved));
      draft = JSON.parse(JSON.stringify(saved));
      return saved;
    },
  };
  return model;
}

/** Bulk Danbooru lookup of the loaded game's character CSV names; runs only when the player presses the button. */
export function danbooruSection(doc, invoke, subscribe, onError, translateNames) {
  const summary = el(doc, "div", { id: "danbooru-summary", class: "cfg-meta" });
  const retry = el(doc, "input", { type: "checkbox", id: "danbooru-retry" });
  const useLlm = el(doc, "input", { type: "checkbox", id: "danbooru-use-llm" });
  useLlm.checked = !!translateNames;
  useLlm.disabled = !translateNames;
  let cancelled = false;
  const start = el(doc, "button", { type: "button", id: "danbooru-prefetch-btn", text: "遊んでいるバリアントのキャラを一括取得" });
  const cancel = el(doc, "button", { type: "button", id: "danbooru-cancel-btn", text: "中止" });
  const progress = el(doc, "div", { id: "danbooru-progress", class: "danbooru-progress", role: "status" });
  cancel.disabled = true;
  const describe = (s) => {
    if (!s?.loaded) return "ゲームを読み込むと、そのバリアントのキャラ CSV の名前をまとめて検索できます。";
    if (!s.names) return `${s.variant}: キャラ CSV に名前がありません。`;
    return `${s.variant}: キャラ ${s.names} 人のうち 対応済み ${s.resolved} / 該当なし ${s.unresolved} / 未検索 ${Math.max(0, s.names - s.resolved - s.unresolved)}・英訳済み ${s.translated ?? 0}（辞書のキャラ ${s.cached_characters} 件）`;
  };
  const refresh = async () => {
    try {
      const s = await invoke("danbooru_dict_summary", {});
      summary.textContent = describe(s);
      start.disabled = !s?.loaded || !s.names || s.running;
      cancel.disabled = !s?.running;
    } catch (e) {
      summary.textContent = String(e?.message ?? e);
    }
  };
  const show = (p) => {
    if (!p) return;
    const counts = `対応 ${p.resolved} / 該当なし ${p.unresolved} / スキップ ${p.skipped}${p.errors ? ` / エラー ${p.errors}` : ""}`;
    if (p.finished) {
      const head = p.cancelled ? "中止しました" : p.errors && p.done < p.total ? "通信エラーが続いたため止めました" : "完了しました";
      progress.textContent = `${head}（${p.done}/${p.total}）${counts}${p.last_error ? ` — ${p.last_error}` : ""}`;
    } else {
      progress.textContent = `取得中 ${p.done}/${p.total}${p.current ? `「${p.current}」` : ""} — ${counts}`;
    }
  };
  // LLM translation in batches; stops on failure (the Danbooru search still runs with the Japanese names).
  const translateAll = async () => {
    let done = 0;
    for (;;) {
      if (cancelled) return "英訳を中止しました";
      progress.textContent = `LLM で名前を英訳中…（${done} 人済み）`;
      const result = await translateNames({ names: null, retranslate: false });
      if (!result?.ok) {
        return `英訳できませんでした（${result?.error ?? (result?.needs_confirmation || result?.blocked_remote ? "外部送信が許可されていません" : "不明なエラー")}）。日本語名だけで検索します`;
      }
      done += result.data?.translated?.length ?? 0;
      if (!result.data?.remaining) return "";
    }
  };
  start.addEventListener("click", async () => {
    start.disabled = true;
    cancel.disabled = false;
    cancelled = false;
    progress.textContent = "開始しています…";
    let translateNote = "";
    if (useLlm.checked && translateNames) {
      try {
        translateNote = await translateAll();
      } catch (e) {
        translateNote = `英訳できませんでした（${String(e?.message ?? e)}）。日本語名だけで検索します`;
      }
      if (cancelled) {
        progress.textContent = translateNote;
        cancel.disabled = true;
        await refresh();
        return;
      }
    }
    const unsubscribe = subscribe?.(show);
    try {
      show(await invoke("danbooru_prefetch_start", { retry_unresolved: retry.checked }));
      if (translateNote) progress.textContent += ` — ${translateNote}`;
    } catch (e) {
      progress.textContent = String(e?.message ?? e);
      onError?.(e);
    } finally {
      unsubscribe?.();
      cancel.disabled = true;
      await refresh();
    }
  });
  cancel.addEventListener("click", async () => {
    cancel.disabled = true;
    cancelled = true;
    try { await invoke("danbooru_prefetch_cancel", {}); } catch (e) { onError?.(e); }
  });
  refresh();
  return el(doc, "div", { class: "llm-danbooru" },
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" },
        el(doc, "span", { class: "cfg-label", text: "Danbooru 外見辞書" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", {
          text: "キャラ名を danbooru.donmai.us で検索し、キャラクタータグとよく描かれる外見タグを手元の辞書に保存します。日本語名のままでは見つからないキャラが多いため、先に LLM で名前をローマ字・英語名・タグ候補に直してから検索します。作品と名前が確実に一致したキャラだけを自動登録し、曖昧な名前は挿絵タブの「Danbooru で検索」で選べます。Danbooru へ送るのはキャラ名と検索語だけで、ボタンを押したときだけ通信します。",
        }))),
      el(doc, "div", { class: "cfg-control" }, summary)),
    el(doc, "label", { class: "row" }, useLlm, "LLM で名前を英訳してから検索する（推奨・LLM 接続設定を使用）"),
    el(doc, "label", { class: "row" }, retry, "「該当なし」になった名前も検索し直す"),
    el(doc, "div", { class: "row" }, start, cancel),
    progress,
  );
}

export async function showLlmDialog({ doc, invoke, onSaved, onError, subscribeDanbooru, translateNames }) {
  const model = createLlmModel(invoke, async ({ endpoint, preview }) => {
    const before = JSON.stringify(model.config);
    const approved = await showRemoteConfirmDialog({ doc, endpoint, preview });
    return approved && m.overlay.isConnected && before === JSON.stringify(model.config);
  });
  await model.load();
  const m = openModal(doc, "LLM 接続設定（OpenAI 互換）", { wide: true });

  const cfg = () => model.config;
  // 取得した候補の一覧。<datalist> だと WebView2 は入力欄の現在値に一致する候補しか出さず、
  // 設定済みのモデル 1 件しか選べなくなるため、全件を並べた <select> を入力欄の横に置く。
  // 選ぶと入力欄に書き込み、手入力したときと同じ input / change イベントを発火する。
  const listPicker = (id, input) => {
    const sel = el(doc, "select", { id, class: "list-picker", "aria-label": "一覧から選択" });
    sel.addEventListener("change", () => {
      const value = sel.value;
      if (!value) return;
      const target = input();
      target.value = value;
      for (const type of ["input", "change"]) target.dispatchEvent?.(new Event(type, { bubbles: true }));
      sel.value = "";
    });
    fillPicker(sel, []);
    return sel;
  };
  const fillPicker = (sel, items) => {
    const list = items ?? [];
    sel.replaceChildren(
      el(doc, "option", { value: "", text: list.length ? `一覧から選択 (${list.length})` : "一覧なし" }),
      ...list.map((name) => el(doc, "option", { value: name, text: name })),
    );
    sel.value = "";
    sel.disabled = list.length === 0;
  };
  const enabledIn = el(doc, "input", { type: "checkbox", id: "llm-enabled" });
  const baseUrlIn = el(doc, "input", { type: "text", id: "llm-base-url", placeholder: "http://localhost:1234/v1" });
  const apiKeyIn = el(doc, "input", { type: "password", id: "llm-api-key", autocomplete: "off", placeholder: "ローカル環境では空欄可" });
  const toggleKeyBtn = el(doc, "button", { type: "button", text: "表示" });
  toggleKeyBtn.addEventListener("click", () => {
    const show = apiKeyIn.type === "password";
    apiKeyIn.type = show ? "text" : "password";
    toggleKeyBtn.textContent = show ? "隠す" : "表示";
  });

  const modelList = listPicker("llm-model-list", () => modelIn);
  const modelIn = el(doc, "input", { type: "text", id: "llm-model", placeholder: "モデル ID (例: gemma4-12b-qat-uncensored-hauhaucs-balanced)" });
  const fetchBtn = el(doc, "button", { type: "button", id: "llm-fetch-models", text: "モデル取得" });
  const effortSel = el(doc, "select", { id: "llm-reasoning" },
    el(doc, "option", { value: "", text: "指定しない（省略）" }),
    el(doc, "option", { value: "none", text: "none" }),
    el(doc, "option", { value: "low", text: "low" }),
    el(doc, "option", { value: "medium", text: "medium" }),
    el(doc, "option", { value: "high", text: "high" }),
  );
  const tempIn = el(doc, "input", { type: "number", id: "llm-temperature", step: "0.1", min: "0", max: "2", placeholder: "0.7" });
  const maxTokIn = el(doc, "input", { type: "number", id: "llm-max-tokens", min: "1", placeholder: "512" });
  const timeoutIn = el(doc, "input", { type: "number", id: "llm-timeout", min: "1", max: "600" });
  const sysPromptIn = el(doc, "textarea", { id: "llm-system-prompt", class: "llm-textarea", rows: "3", placeholder: "任意のシステムプロンプト" });

  const testPromptIn = el(doc, "input", { type: "text", id: "llm-test-prompt", placeholder: "テストメッセージ（空欄時は定型挨拶）" });
  const testBtn = el(doc, "button", { type: "button", id: "llm-test-btn", text: "接続テスト" });
  const resultBox = el(doc, "div", { id: "llm-test-result", class: "llm-test-result hidden" });
  const saveBtn = el(doc, "button", { type: "button", id: "llm-save", class: "primary", text: "保存" });

  const badge = el(doc, "span", { class: "llm-endpoint-badge" });
  const caution = el(doc, "p", { class: "llm-caution", text: "外部サービスに送信されます。送信内容と接続先を確認してください。" });
  const policy = el(doc, "select", { "aria-label": "外部送信ポリシー" },
    el(doc, "option", { value: "local_only", text: "推奨・ローカル限定" }),
    el(doc, "option", { value: "confirm_remote", text: "送信前に確認" }),
    el(doc, "option", { value: "allow_remote", text: "常に許可" }),
  );
  const mask = el(doc, "input", { type: "checkbox" });
  const warmup = el(doc, "input", { type: "checkbox" });
  const translateLang = el(doc, "select", { "aria-label": "翻訳先の言語" },
    ...LLM_TRANSLATE_LANGS.map(([code, label]) => el(doc, "option", { value: code, text: label })),
  );
  const profileSelect = el(doc, "select", { "aria-label": "用途別プロファイル" },
    ...LLM_PROFILE_KEYS.map((key) => el(doc, "option", { value: key, text: LLM_PROFILE_LABELS[key] })),
  );
  const embeddingNote = el(doc, "p", { class: "llm-caution",
    text: "単一 GPU で大規模なローカル LLM と Embedding モデルを同時に使うと、VRAM が不足する場合があります。" });
  const profileControls = [
    ["model", "モデル", "text"], ["reasoning_effort", "推論レベル", "select"],
    ["max_tokens", "最大トークン数", "number"], ["temperature", "Temperature", "number"],
    ["base_url", "エンドポイント URL", "text"], ["api_key", "API キー", "password"],
    ["timeout_secs", "タイムアウト（秒）", "number"], ["system_prompt", "システムプロンプト", "text"],
  ].map(([key, label, type]) => {
    const control = type === "select"
      ? el(doc, "select", {}, ...["", "none", "low", "medium", "high"].map((v) =>
        el(doc, "option", { value: v, text: v || "共通設定を使用" })))
      : el(doc, "input", { type, step: key === "temperature" ? "any" : undefined, placeholder: "共通設定を使用" });
    control.addEventListener(type === "select" ? "change" : "input", () => {
      control.classList.toggle("invalid", control.validity.badInput
        || !model.setProfileField(profileSelect.value, key, control.value));
    });
    return { key, control, row: el(doc, "label", { class: "llm-profile-field", text: label }, control) };
  });
  const syncProfile = () => {
    for (const { key, control } of profileControls) {
      control.value = cfg().profiles?.[profileSelect.value]?.[key] ?? "";
      control.classList.remove("invalid");
    }
    embeddingNote.hidden = profileSelect.value !== "embedding";
  };
  profileSelect.addEventListener("change", syncProfile);
  const profiles = el(doc, "details", { class: "llm-profiles" },
    el(doc, "summary", { text: "用途別プロファイル設定" }), profileSelect,
    ...profileControls.map(({ row }) => row), embeddingNote,
    el(doc, "button", { type: "button", text: "上書きをクリア", onclick: () => {
      model.clearProfile(profileSelect.value);
      syncProfile();
    } }),
  );
  const syncEndpoint = () => {
    const local = isLoopbackUrl(cfg().base_url);
    badge.textContent = local ? "LOCAL" : "REMOTE";
    badge.dataset.remote = String(!local);
    caution.hidden = local || cfg().remote_policy !== "allow_remote";
  };
  const tracked = [enabledIn, baseUrlIn, apiKeyIn, modelIn, effortSel, tempIn, maxTokIn, timeoutIn, sysPromptIn];

  const comfyEnabledIn = el(doc, "input", { type: "checkbox", id: "comfy-enabled" });
  const comfyBaseUrlIn = el(doc, "input", { type: "text", id: "comfy-base-url", placeholder: "http://127.0.0.1:8188" });
  const comfyBadge = el(doc, "span", { class: "llm-endpoint-badge" });
  const comfyPolicySel = el(doc, "select", { id: "comfy-remote-policy", "aria-label": "ComfyUI 外部送信ポリシー" },
    el(doc, "option", { value: "local_only", text: "推奨・ローカル限定" }),
    el(doc, "option", { value: "confirm_remote", text: "送信前に確認" }),
    el(doc, "option", { value: "allow_remote", text: "常に許可" }),
  );
  const comfyApiKeyIn = el(doc, "input", { type: "password", id: "comfy-api-key", autocomplete: "off", placeholder: "ローカル環境では空欄可" });
  const comfyToggleKeyBtn = el(doc, "button", { type: "button", text: "表示" });
  comfyToggleKeyBtn.addEventListener("click", () => {
    const show = comfyApiKeyIn.type === "password";
    comfyApiKeyIn.type = show ? "text" : "password";
    comfyToggleKeyBtn.textContent = show ? "隠す" : "表示";
  });
  const comfyQuickModelSel = el(doc, "select", { id: "comfy-quick-model" },
    el(doc, "option", { value: "", text: "（モデル一覧を取得後に Checkpoint / UNET を選択）" }),
  );
  const comfyAutoDetectIn = el(doc, "input", { type: "checkbox", id: "comfy-auto-detect" });
  comfyAutoDetectIn.checked = true;
  const comfyAutoFillBtn = el(doc, "button", { type: "button", id: "comfy-auto-fill", text: "現在のモデルから自動補完" });
  const comfyAutoStatusBox = el(doc, "div", { id: "comfy-auto-status", class: "llm-auto-status hidden" });
  const comfyLoaderModeSel = el(doc, "select", { id: "comfy-loader-mode" },
    el(doc, "option", { value: "checkpoint", text: "チェックポイント (CheckpointLoaderSimple)" }),
    el(doc, "option", { value: "unet", text: "拡散モデル個別読込 (UNETLoader)" }),
  );
  const comfyCkptList = listPicker("comfy-checkpoint-list", () => comfyCkptIn);
  const comfyCkptIn = el(doc, "input", { type: "text", id: "comfy-checkpoint", placeholder: "空欄時は ComfyUI の先頭モデルを自動選択" });
  const comfyFetchBtn = el(doc, "button", { type: "button", id: "comfy-fetch-checkpoints", text: "モデル一覧を取得" });
  const comfyUnetList = listPicker("comfy-unet-list", () => comfyUnetIn);
  const comfyUnetIn = el(doc, "input", { type: "text", id: "comfy-unet-name", placeholder: "空欄時は diffusion_models 先頭を自動選択" });
  const comfyUnetDtypeSel = el(doc, "select", { id: "comfy-unet-dtype" },
    el(doc, "option", { value: "default", text: "default" }),
    el(doc, "option", { value: "fp8_e4m3fn", text: "fp8_e4m3fn" }),
    el(doc, "option", { value: "fp8_e4m3fn_fast", text: "fp8_e4m3fn_fast" }),
    el(doc, "option", { value: "fp8_e5m2", text: "fp8_e5m2" }),
  );
  const comfyClipList = listPicker("comfy-clip-list", () => comfyClipIn);
  const comfyClip2List = listPicker("comfy-clip2-list", () => comfyClip2In);
  const comfyClipIn = el(doc, "input", { type: "text", id: "comfy-clip-name", placeholder: "任意: checkpoint 未同梱時 (例: JANIMA_v10_txt.safetensors)" });
  const comfyClip2In = el(doc, "input", { type: "text", id: "comfy-clip-name2", placeholder: "任意: 2つ目指定時 DualCLIPLoader を使用 (例: t5xxl_fp8_e4m3fn.safetensors)" });
  const comfyClipTypeList = listPicker("comfy-clip-type-list", () => comfyClipTypeIn);
  const comfyClipTypeIn = el(doc, "input", { type: "text", id: "comfy-clip-type", placeholder: "空欄時: 単体=stable_diffusion / Dual=flux (Anima=stable_diffusion)" });
  const comfyVaeList = listPicker("comfy-vae-list", () => comfyVaeIn);
  const comfyVaeIn = el(doc, "input", { type: "text", id: "comfy-vae-name", placeholder: "任意: checkpoint 未同梱時 (例: qwen_image_vae.safetensors / ae.safetensors)" });
  const comfyLatentSel = el(doc, "select", { id: "comfy-latent-type" },
    el(doc, "option", { value: "standard", text: "標準 4ch (EmptyLatentImage / SD1.5・SDXL・Illustrious・Anima)" }),
    el(doc, "option", { value: "sd3", text: "16ch (EmptySD3LatentImage / Flux・SD3・Z-Image・Qwen)" }),
  );
  const comfySamplerList = listPicker("comfy-sampler-list", () => comfySamplerIn);
  const comfySamplerIn = el(doc, "input", { type: "text", id: "comfy-sampler-name", placeholder: "euler / er_sde / dpmpp_2m 等" });
  const comfySchedulerList = listPicker("comfy-scheduler-list", () => comfySchedulerIn);
  const comfySchedulerIn = el(doc, "input", { type: "text", id: "comfy-scheduler", placeholder: "normal / simple / sgm_uniform 等" });
  const comfyWidthIn = el(doc, "input", { type: "number", id: "comfy-width", min: "64", max: "4096" });
  const comfyHeightIn = el(doc, "input", { type: "number", id: "comfy-height", min: "64", max: "4096" });
  const comfyStepsIn = el(doc, "input", { type: "number", id: "comfy-steps", min: "1", max: "150" });
  const comfyCfgIn = el(doc, "input", { type: "number", id: "comfy-cfg", step: "0.5", min: "0", max: "30" });
  const comfyTimeoutIn = el(doc, "input", { type: "number", id: "comfy-timeout", min: "5", max: "600" });
  const comfyStyleIn = el(doc, "input", { type: "text", id: "comfy-style-prefix", placeholder: "例: masterpiece, best quality" });
  const comfyPromptStyleSel = el(doc, "select", { id: "comfy-prompt-style" },
    el(doc, "option", { value: "auto", text: "自動（モデル名から判定）" }),
    el(doc, "option", { value: "tags", text: "Danbooru タグ（SDXL・Illustrious・Pony 等）" }),
    el(doc, "option", { value: "mixed", text: "タグ＋短文（Anima）" }),
    el(doc, "option", { value: "natural", text: "自然文（Flux・Qwen-Image・Z-Image 等）" }),
  );
  const comfyNegIn = el(doc, "textarea", { id: "comfy-default-negative", class: "llm-textarea", rows: "2", placeholder: "既定のネガティブプロンプト" });
  const comfyFreeVramIn = el(doc, "input", { type: "checkbox", id: "comfy-free-vram" });
  const comfyWorkflowIn = el(doc, "textarea", {
    id: "comfy-workflow-json",
    class: "llm-textarea",
    rows: "4",
    placeholder: "空欄時は標準 txt2img を使用。カスタム時は {{prompt}} / {{negative}} / {{seed}} / {{width}} / {{height}} / {{steps}} / {{cfg}} / {{checkpoint}} が使えます",
  });
  const comfyTestBtn = el(doc, "button", { type: "button", id: "comfy-test-btn", text: "ComfyUI 接続テスト" });
  const comfyResultBox = el(doc, "div", { id: "comfy-test-result", class: "llm-test-result hidden" });
  const comfyTracked = [
    comfyEnabledIn, comfyBaseUrlIn, comfyPolicySel, comfyApiKeyIn, comfyLoaderModeSel,
    comfyCkptIn, comfyUnetIn, comfyUnetDtypeSel, comfyClipIn, comfyClip2In, comfyClipTypeIn,
    comfyVaeIn, comfyLatentSel, comfySamplerIn, comfySchedulerIn,
    comfyWidthIn, comfyHeightIn, comfyStepsIn, comfyCfgIn, comfyTimeoutIn,
    comfyStyleIn, comfyPromptStyleSel, comfyNegIn, comfyFreeVramIn, comfyWorkflowIn,
  ];
  const comfyCkptRow = el(doc, "div", { class: "cfg-row" },
    el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-checkpoint", class: "cfg-label", text: "チェックポイント名" })),
    el(doc, "div", { class: "cfg-control" }, comfyCkptIn, comfyCkptList));
  const comfyUnetRow = el(doc, "div", { class: "cfg-row" },
    el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-unet-name", class: "cfg-label", text: "拡散モデル (UNETLoader)" })),
    el(doc, "div", { class: "cfg-control" }, comfyUnetIn, comfyUnetList));
  const comfyUnetDtypeRow = el(doc, "div", { class: "cfg-row" },
    el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-unet-dtype", class: "cfg-label", text: "UNET 量子化 (weight_dtype)" })),
    el(doc, "div", { class: "cfg-control" }, comfyUnetDtypeSel));
  const fillDatalist = fillPicker;
  let quickModelKeys = new Set();
  const syncComfyQuickModel = () => {
    const cc = model.comfyDraft();
    const mode = cc.loader_mode === "unet" ? "unet" : "checkpoint";
    const name = mode === "unet" ? (cc.unet_name ?? "").trim() : (cc.checkpoint ?? "").trim();
    const key = name ? `${mode}::${name}` : "";
    comfyQuickModelSel.value = quickModelKeys.has(key) ? key : "";
  };
  const syncComfyClipTypes = () => {
    const dual = comfyClip2In.value.trim() !== "";
    const cat = model.comfyCatalog;
    const list = dual
      ? (cat?.dual_clip_types?.length ? cat.dual_clip_types : DEFAULT_DUAL_CLIP_TYPES)
      : (cat?.clip_types?.length ? cat.clip_types : DEFAULT_SINGLE_CLIP_TYPES);
    fillDatalist(comfyClipTypeList, list);
  };
  const applyComfyCatalog = (cat) => {
    if (!cat) return;
    fillDatalist(comfyCkptList, cat.checkpoints);
    fillDatalist(comfyUnetList, cat.unets);
    fillDatalist(comfyClipList, cat.clips);
    fillDatalist(comfyClip2List, cat.clips);
    fillDatalist(comfyVaeList, cat.vaes);
    fillDatalist(comfySamplerList, cat.samplers);
    fillDatalist(comfySchedulerList, cat.schedulers);

    quickModelKeys = new Set();
    const opts = [el(doc, "option", { value: "", text: "（選択すると CLIP / VAE・方式を自動設定）" })];
    if (cat.checkpoints?.length) {
      const grp = el(doc, "optgroup", { label: "Checkpoints (CheckpointLoaderSimple)" },
        ...cat.checkpoints.map((name) => {
          const val = `checkpoint::${name}`;
          quickModelKeys.add(val);
          return el(doc, "option", { value: val, text: name });
        }));
      opts.push(grp);
    }
    if (cat.unets?.length) {
      const grp = el(doc, "optgroup", { label: "Diffusion Models (UNETLoader)" },
        ...cat.unets.map((name) => {
          const val = `unet::${name}`;
          quickModelKeys.add(val);
          return el(doc, "option", { value: val, text: name });
        }));
      opts.push(grp);
    }
    comfyQuickModelSel.replaceChildren(...opts);
    syncComfyQuickModel();
    syncComfyClipTypes();
  };
  const syncComfyMode = () => {
    const unetMode = comfyLoaderModeSel.value === "unet";
    comfyCkptRow.hidden = unetMode;
    comfyUnetRow.hidden = !unetMode;
    comfyUnetDtypeRow.hidden = !unetMode;
    comfyClipIn.placeholder = unetMode
      ? "必須: text_encoders 内 (例: clip_l.safetensors / qwen_3_06b_base.safetensors)"
      : "任意: checkpoint 未同梱時 (例: JANIMA_v10_txt.safetensors)";
    comfyVaeIn.placeholder = unetMode
      ? "必須: 外部 VAE (例: ae.safetensors / qwen_image_vae.safetensors)"
      : "任意: checkpoint 未同梱時 (例: qwen_image_vae.safetensors / ae.safetensors)";
    syncComfyClipTypes();
  };
  const syncComfyEndpoint = () => {
    const cc = model.comfyDraft();
    const local = isLoopbackUrl(cc.base_url);
    comfyBadge.textContent = local ? "LOCAL" : "REMOTE";
    comfyBadge.dataset.remote = String(!local);
  };
  const syncComfy = () => {
    const cc = model.comfyDraft();
    comfyEnabledIn.checked = !!cc.enabled;
    comfyBaseUrlIn.value = cc.base_url ?? "";
    comfyPolicySel.value = cc.remote_policy ?? "local_only";
    comfyApiKeyIn.value = cc.api_key ?? "";
    comfyLoaderModeSel.value = cc.loader_mode ?? "checkpoint";
    comfyCkptIn.value = cc.checkpoint ?? "";
    comfyUnetIn.value = cc.unet_name ?? "";
    comfyUnetDtypeSel.value = cc.unet_weight_dtype ?? "default";
    comfyClipIn.value = cc.clip_name ?? "";
    comfyClip2In.value = cc.clip_name2 ?? "";
    comfyClipTypeIn.value = cc.clip_type ?? "";
    comfyVaeIn.value = cc.vae_name ?? "";
    comfyLatentSel.value = cc.latent_type ?? "standard";
    comfySamplerIn.value = cc.sampler_name ?? "euler";
    comfySchedulerIn.value = cc.scheduler ?? "normal";
    comfyWidthIn.value = cc.width ?? 768;
    comfyHeightIn.value = cc.height ?? 1024;
    comfyStepsIn.value = cc.steps ?? 20;
    comfyCfgIn.value = cc.cfg ?? 7.0;
    comfyTimeoutIn.value = cc.timeout_secs ?? 180;
    comfyStyleIn.value = cc.style_prefix ?? "";
    comfyPromptStyleSel.value = cc.prompt_style ?? "auto";
    comfyNegIn.value = cc.default_negative ?? "";
    comfyFreeVramIn.checked = !!cc.free_vram_after;
    comfyWorkflowIn.value = cc.workflow_json ?? "";
    syncComfyEndpoint();
    syncComfyMode();
    syncComfyQuickModel();
    comfyTracked.forEach((ctrl) => ctrl.classList.remove("invalid"));
  };
  const syncFromDraft = () => {
    const c = cfg();
    enabledIn.checked = !!c.enabled;
    baseUrlIn.value = c.base_url ?? "";
    apiKeyIn.value = c.api_key ?? "";
    modelIn.value = c.model ?? "";
    effortSel.value = c.reasoning_effort ?? "";
    tempIn.value = c.temperature ?? "";
    maxTokIn.value = c.max_tokens ?? "";
    timeoutIn.value = c.timeout_secs ?? 60;
    sysPromptIn.value = c.system_prompt ?? "";
    policy.value = c.remote_policy ?? "local_only";
    mask.checked = c.mask_sensitive ?? true;
    warmup.checked = c.warmup_on_load ?? false;
    translateLang.value = c.translate_lang ?? "ja";
    syncEndpoint();
    syncProfile();
    syncComfy();
    tracked.forEach((ctrl) => ctrl.classList.remove("invalid"));
  };
  syncFromDraft();

  const bindComfy = (input, key, read = () => input.value) => {
    const evt = input.type === "checkbox" || input.tagName === "SELECT" ? "change" : "input";
    input.addEventListener(evt, () => {
      input.classList.toggle("invalid", !model.setComfyField(key, read()));
    });
  };
  bindComfy(comfyEnabledIn, "enabled", () => comfyEnabledIn.checked);
  bindComfy(comfyBaseUrlIn, "base_url");
  comfyBaseUrlIn.addEventListener("input", syncComfyEndpoint);
  bindComfy(comfyPolicySel, "remote_policy");
  bindComfy(comfyApiKeyIn, "api_key");
  bindComfy(comfyLoaderModeSel, "loader_mode");
  comfyLoaderModeSel.addEventListener("change", syncComfyMode);
  bindComfy(comfyCkptIn, "checkpoint");
  bindComfy(comfyUnetIn, "unet_name");
  bindComfy(comfyUnetDtypeSel, "unet_weight_dtype");
  bindComfy(comfyClipIn, "clip_name");
  bindComfy(comfyClip2In, "clip_name2");
  comfyClip2In.addEventListener("input", syncComfyClipTypes);
  bindComfy(comfyClipTypeIn, "clip_type");
  bindComfy(comfyVaeIn, "vae_name");
  bindComfy(comfyLatentSel, "latent_type");
  bindComfy(comfySamplerIn, "sampler_name");
  bindComfy(comfySchedulerIn, "scheduler");
  bindComfy(comfyWidthIn, "width");
  bindComfy(comfyHeightIn, "height");
  bindComfy(comfyStepsIn, "steps");
  bindComfy(comfyCfgIn, "cfg");
  bindComfy(comfyTimeoutIn, "timeout_secs");
  bindComfy(comfyStyleIn, "style_prefix");
  bindComfy(comfyPromptStyleSel, "prompt_style");
  bindComfy(comfyNegIn, "default_negative");
  bindComfy(comfyFreeVramIn, "free_vram_after", () => comfyFreeVramIn.checked);
  bindComfy(comfyWorkflowIn, "workflow_json");

  const comfyShowResult = (ok, title, lines = []) => {
    comfyResultBox.className = `llm-test-result ${ok ? "ok" : "err"}`;
    comfyResultBox.replaceChildren(el(doc, "div", { class: "llm-meta", text: title }));
    for (const line of lines) {
      if (line) comfyResultBox.appendChild(el(doc, "div", { class: "llm-reply", text: line }));
    }
  };
  let autoDetectSeq = 0;
  const showComfyAutoStatus = (hasWarn, title, warnings = []) => {
    if (!title && !warnings.length) {
      comfyAutoStatusBox.className = "llm-auto-status hidden";
      comfyAutoStatusBox.replaceChildren();
      return;
    }
    comfyAutoStatusBox.className = `llm-auto-status ${hasWarn ? "warn" : "ok"}`;
    const nodes = [];
    if (title) nodes.push(el(doc, "div", { class: "llm-meta", text: title }));
    for (const w of warnings) {
      if (w) nodes.push(el(doc, "div", { class: "llm-reply", text: w }));
    }
    comfyAutoStatusBox.replaceChildren(...nodes);
  };
  const runComfyAutoDetect = async (loaderMode, modelName, { showWhenUnmatched = false } = {}) => {
    const seq = ++autoDetectSeq;
    const trimmed = String(modelName ?? "").trim();
    if (!trimmed) {
      if (showWhenUnmatched) showComfyAutoStatus(true, "モデル名が未入力です");
      else showComfyAutoStatus(false, "", []);
      return null;
    }
    try {
      const res = await model.suggestComfyPreset(loaderMode, trimmed);
      if (seq !== autoDetectSeq || !res) return null;
      const warnings = Array.isArray(res.warnings) ? res.warnings : [];
      if (res.matched) {
        model.applyComfySuggestion(res);
        syncComfy();
        const clipText = res.clip_name2
          ? `${res.clip_name || "?"} + ${res.clip_name2}`
          : (res.clip_name || "同梱/なし");
        const vaeText = res.vae_name || "同梱/なし";
        const stepsText = res.steps != null ? `${res.steps} steps` : "-";
        const cfgText = res.cfg != null ? `CFG ${res.cfg}` : "-";
        const summary = `自動設定 [${res.family_label}]: CLIP=${clipText} / VAE=${vaeText} / ${res.sampler_name}・${res.scheduler} / ${stepsText} / ${cfgText}`;
        showComfyAutoStatus(warnings.length > 0, summary, warnings);
      } else if (showWhenUnmatched || warnings.length) {
        showComfyAutoStatus(true, `${res.family_label || "判定不可"}`, warnings);
      }
      return res;
    } catch (e) {
      if (showWhenUnmatched) showComfyAutoStatus(true, "自動補完に失敗しました", [String(e)]);
      return null;
    }
  };
  comfyQuickModelSel.addEventListener("change", async () => {
    const raw = comfyQuickModelSel.value;
    if (!raw) return;
    const idx = raw.indexOf("::");
    if (idx <= 0) return;
    const mode = raw.slice(0, idx);
    const name = raw.slice(idx + 2);
    model.setComfyField("loader_mode", mode);
    model.setComfyField(mode === "unet" ? "unet_name" : "checkpoint", name);
    syncComfy();
    if (comfyAutoDetectIn.checked) {
      await runComfyAutoDetect(mode, name, { showWhenUnmatched: true });
    }
  });
  comfyAutoFillBtn.addEventListener("click", async () => {
    const mode = comfyLoaderModeSel.value === "unet" ? "unet" : "checkpoint";
    const name = (mode === "unet" ? comfyUnetIn.value : comfyCkptIn.value).trim();
    await runComfyAutoDetect(mode, name, { showWhenUnmatched: true });
  });
  comfyCkptIn.addEventListener("change", async () => {
    syncComfyQuickModel();
    if (comfyAutoDetectIn.checked && comfyCkptIn.value.trim()) {
      await runComfyAutoDetect("checkpoint", comfyCkptIn.value.trim());
    }
  });
  comfyUnetIn.addEventListener("change", async () => {
    syncComfyQuickModel();
    if (comfyAutoDetectIn.checked && comfyUnetIn.value.trim()) {
      await runComfyAutoDetect("unet", comfyUnetIn.value.trim());
    }
  });

  const bind = (input, key, read = () => input.value) => {
    const evt = input.type === "checkbox" || input.tagName === "SELECT" ? "change" : "input";
    input.addEventListener(evt, () => {
      input.classList.toggle("invalid", !model.set(key, read()));
    });
  };
  bind(enabledIn, "enabled", () => enabledIn.checked);
  bind(baseUrlIn, "base_url");
  bind(policy, "remote_policy");
  bind(mask, "mask_sensitive", () => mask.checked);
  bind(warmup, "warmup_on_load", () => warmup.checked);
  bind(translateLang, "translate_lang");
  baseUrlIn.addEventListener("input", syncEndpoint);
  policy.addEventListener("change", syncEndpoint);
  bind(apiKeyIn, "api_key");
  bind(modelIn, "model");
  bind(effortSel, "reasoning_effort");
  bind(tempIn, "temperature");
  bind(maxTokIn, "max_tokens");
  bind(timeoutIn, "timeout_secs");
  bind(sysPromptIn, "system_prompt");

  const setBusy = (on) => {
    fetchBtn.disabled = on;
    testBtn.disabled = on;
    comfyFetchBtn.disabled = on;
    comfyTestBtn.disabled = on;
    saveBtn.disabled = on;
  };
  comfyFetchBtn.addEventListener("click", async () => {
    setBusy(true);
    try {
      const cat = await model.fetchComfyModels();
      if (cat === null) return;
      applyComfyCatalog(cat);
      const ckpts = cat.checkpoints ?? [];
      const unets = cat.unets ?? [];
      const clips = cat.clips ?? [];
      const vaes = cat.vaes ?? [];
      const samplers = cat.samplers ?? [];
      if (!ckpts.length && !unets.length && !clips.length && !vaes.length) {
        comfyShowResult(false, "モデルが見つかりません（0 件）", ["ComfyUI の models/checkpoints・diffusion_models・text_encoders・vae を確認してください。"]);
      } else {
        const previewLines = [];
        if (ckpts.length) previewLines.push(`Checkpoints: ${ckpts.join(", ")}`);
        if (unets.length) previewLines.push(`UNET: ${unets.join(", ")}`);
        if (clips.length) previewLines.push(`CLIP: ${clips.join(", ")}`);
        if (vaes.length) previewLines.push(`VAE: ${vaes.join(", ")}`);
        comfyShowResult(
          true,
          `一覧を取得しました（Checkpoint:${ckpts.length} / UNET:${unets.length} / CLIP:${clips.length} / VAE:${vaes.length} / Sampler:${samplers.length}）`,
          previewLines,
        );
      }
    } catch (e) {
      comfyShowResult(false, "モデル一覧の取得に失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });
  comfyTestBtn.addEventListener("click", async () => {
    setBusy(true);
    comfyShowResult(true, "ComfyUI 接続テスト実行中…");
    try {
      const res = await model.testComfyConnection();
      if (res === null) { comfyResultBox.classList.add("hidden"); return; }
      if (res.ok) {
        if (Array.isArray(res.checkpoints) && res.checkpoints.length) {
          fillDatalist(comfyCkptList, res.checkpoints);
        }
        const ver = res.comfyui_version ? `ComfyUI ${res.comfyui_version}` : "ComfyUI";
        const dev = res.device_name ? ` / ${res.device_name}` : "";
        const cnt = ` / モデル数: ${(res.checkpoints ?? []).length}`;
        comfyShowResult(true, `成功 (${res.elapsed_ms} ms) — ${ver}${dev}${cnt}`);
      } else {
        comfyShowResult(false, `失敗 (${res.elapsed_ms} ms)`, [res.error ?? "不明なエラー"]);
      }
    } catch (e) {
      comfyShowResult(false, "ComfyUI 接続テストに失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });
  const showResult = (ok, title, lines = []) => {
    resultBox.className = `llm-test-result ${ok ? "ok" : "err"}`;
    resultBox.replaceChildren(el(doc, "div", { class: "llm-meta", text: title }));
    for (const line of lines) {
      if (line) resultBox.appendChild(el(doc, "div", { class: "llm-reply", text: line }));
    }
  };

  const presetRow = el(doc, "div", { class: "llm-presets" }, el(doc, "span", { class: "llm-preset-label", text: "プリセット:" }));
  for (const p of LLM_PRESETS) {
    presetRow.appendChild(el(doc, "button", {
      type: "button",
      text: p.label,
      onclick: () => { model.applyPreset(p.id); syncFromDraft(); },
    }));
  }

  fetchBtn.addEventListener("click", async () => {
    setBusy(true);
    try {
      const list = await model.fetchModels();
      if (list === null) return;
      fillDatalist(modelList, list.map((item) => item.id));
      if (list.length === 0) {
        showResult(false, "モデルが見つかりません（0 件）", ["LM Studio 等でモデルをロードしてから再度取得してください。"]);
      } else {
        showResult(true, `モデル一覧を取得しました（${list.length} 件）`, [list.map((x) => x.id).join(", ")]);
      }
    } catch (e) {
      showResult(false, "モデル取得に失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });

  testBtn.addEventListener("click", async () => {
    setBusy(true);
    showResult(true, "接続テスト実行中…");
    try {
      const prompt = testPromptIn.value;
      const res = await model.testConnection(prompt);
      if (res === null) { resultBox.classList.add("hidden"); return; }
      if (res.ok) {
        const tok = res.usage ? ` / トークン: ${res.usage.total_tokens} (入力 ${res.usage.prompt_tokens}, 出力 ${res.usage.completion_tokens})` : "";
        const cnt = res.models_count != null ? ` / 公開モデル数: ${res.models_count}` : "";
        const meta = `成功 (${res.elapsed_ms} ms) — モデル: ${res.model}${tok}${cnt}`;
        const lines = [res.reply ? `応答: ${res.reply}` : "応答: (空文字)"];
        if (res.reasoning_content) lines.push(`推論: ${res.reasoning_content}`);
        showResult(true, meta, lines);
      } else {
        showResult(false, `失敗 (${res.elapsed_ms} ms)`, [res.error ?? "不明なエラー"]);
      }
    } catch (e) {
      showResult(false, "接続テストに失敗しました", [String(e)]);
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });

  const grid = el(doc, "div", { class: "cfg-grid" },
    el(doc, "div", { class: "cfg-row bool" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-enabled", class: "cfg-label", text: "LLM 接続機能を有効にする" })),
      el(doc, "div", { class: "cfg-control" }, enabledIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-base-url", class: "cfg-label", text: "エンドポイント URL" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "OpenAI 互換の /v1 ベース URL" }))),
      el(doc, "div", { class: "cfg-control" }, baseUrlIn, badge)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-api-key", class: "cfg-label", text: "API キー" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "認証不要なローカル LLM では空欄" }))),
      el(doc, "div", { class: "cfg-control" }, apiKeyIn, toggleKeyBtn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-model", class: "cfg-label", text: "モデル名" })),
      el(doc, "div", { class: "cfg-control" }, modelIn, modelList, fetchBtn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-reasoning", class: "cfg-label", text: "reasoning_effort" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "思考モード制御（LM Studio / ローカル時は none 推奨）" }))),
      el(doc, "div", { class: "cfg-control" }, effortSel)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-temperature", class: "cfg-label", text: "temperature (0.0〜2.0)" })),
      el(doc, "div", { class: "cfg-control" }, tempIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-max-tokens", class: "cfg-label", text: "max_tokens" })),
      el(doc, "div", { class: "cfg-control" }, maxTokIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-timeout", class: "cfg-label", text: "タイムアウト（秒）" })),
      el(doc, "div", { class: "cfg-control" }, timeoutIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "llm-system-prompt", class: "cfg-label", text: "システムプロンプト" })),
      el(doc, "div", { class: "cfg-control" }, sysPromptIn)),
  );

  const testBox = el(doc, "div", { class: "llm-test-box" },
    el(doc, "div", { class: "row" }, testPromptIn, testBtn),
    resultBox);

  const comfySection = el(doc, "details", { class: "llm-profiles llm-comfyui" },
    el(doc, "summary", { text: "ComfyUI 画像生成設定" }),
    el(doc, "label", { class: "row" }, comfyEnabledIn, "ComfyUI 画像生成を有効にする（LLM_IMAGE_READY() / 挿絵パネル）"),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-base-url", class: "cfg-label", text: "ComfyUI URL" })),
      el(doc, "div", { class: "cfg-control" }, comfyBaseUrlIn, comfyBadge)),
    el(doc, "label", { class: "llm-profile-field", text: "ComfyUI 外部送信ポリシー" }, comfyPolicySel),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-api-key", class: "cfg-label", text: "ComfyUI API キー / Bearer" })),
      el(doc, "div", { class: "cfg-control" }, comfyApiKeyIn, comfyToggleKeyBtn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-quick-model", class: "cfg-label", text: "モデル選択（自動設定）" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "「モデル一覧を取得」後にここから選ぶと CLIP / VAE・方式を自動設定" }))),
      el(doc, "div", { class: "cfg-control" }, comfyQuickModelSel, comfyFetchBtn)),
    el(doc, "div", { class: "row" },
      el(doc, "label", { class: "row" }, comfyAutoDetectIn, "モデル選択時に CLIP / VAE・方式を自動設定"),
      comfyAutoFillBtn),
    comfyAutoStatusBox,
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-loader-mode", class: "cfg-label", text: "読込モード" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "Checkpoint 一括、または UNET + 外部 CLIP / VAE 個別指定" }))),
      el(doc, "div", { class: "cfg-control" }, comfyLoaderModeSel)),
    comfyCkptRow,
    comfyUnetRow,
    comfyUnetDtypeRow,
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-clip-name", class: "cfg-label", text: "外部 CLIP 1 (CLIPLoader)" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "text_encoders 内（空欄時は Checkpoint 同梱 CLIP）" }))),
      el(doc, "div", { class: "cfg-control" }, comfyClipIn, comfyClipList)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-clip-name2", class: "cfg-label", text: "外部 CLIP 2 (DualCLIPLoader)" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "指定時は DualCLIPLoader を使用（Flux 等）" }))),
      el(doc, "div", { class: "cfg-control" }, comfyClip2In, comfyClip2List)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-clip-type", class: "cfg-label", text: "CLIP タイプ (CLIPLoader / DualCLIP type)" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "Anima=stable_diffusion / Z-Image=lumina2 / Qwen=qwen_image / Flux=flux" }))),
      el(doc, "div", { class: "cfg-control" }, comfyClipTypeIn, comfyClipTypeList)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-vae-name", class: "cfg-label", text: "外部 VAE (VAELoader)" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "空欄時は Checkpoint 同梱 VAE を使用" }))),
      el(doc, "div", { class: "cfg-control" }, comfyVaeIn, comfyVaeList)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-latent-type", class: "cfg-label", text: "Latent 形式" })),
      el(doc, "div", { class: "cfg-control" }, comfyLatentSel)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-sampler-name", class: "cfg-label", text: "サンプラー (sampler_name)" })),
      el(doc, "div", { class: "cfg-control" }, comfySamplerIn, comfySamplerList)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-scheduler", class: "cfg-label", text: "スケジューラ (scheduler)" })),
      el(doc, "div", { class: "cfg-control" }, comfySchedulerIn, comfySchedulerList)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-width", class: "cfg-label", text: "幅 (64〜4096 px)" })),
      el(doc, "div", { class: "cfg-control" }, comfyWidthIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-height", class: "cfg-label", text: "高さ (64〜4096 px)" })),
      el(doc, "div", { class: "cfg-control" }, comfyHeightIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-steps", class: "cfg-label", text: "ステップ数 (1〜150)" })),
      el(doc, "div", { class: "cfg-control" }, comfyStepsIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-cfg", class: "cfg-label", text: "CFG スケール (0〜30)" })),
      el(doc, "div", { class: "cfg-control" }, comfyCfgIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-timeout", class: "cfg-label", text: "タイムアウト（5〜600 秒）" })),
      el(doc, "div", { class: "cfg-control" }, comfyTimeoutIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-style-prefix", class: "cfg-label", text: "スタイル接頭辞" })),
      el(doc, "div", { class: "cfg-control" }, comfyStyleIn)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-prompt-style", class: "cfg-label", text: "プロンプト形式" }),
        el(doc, "div", { class: "cfg-meta" }, el(doc, "span", { text: "挿絵タブの自動プロンプトをモデルに合う書き方で作成" }))),
      el(doc, "div", { class: "cfg-control" }, comfyPromptStyleSel)),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-default-negative", class: "cfg-label", text: "既定ネガティブ" })),
      el(doc, "div", { class: "cfg-control" }, comfyNegIn)),
    el(doc, "label", { class: "row" }, comfyFreeVramIn, "生成後に ComfyUI の VRAM を解放する (/free)"),
    el(doc, "p", { class: "llm-caution", text: "※ 単一 GPU (VRAM 16GB クラス) でローカル LLM（LM Studio 等）と併用する場合、VRAM 溢れや極端な速度低下を防ぐためオン推奨です。" }),
    el(doc, "div", { class: "cfg-row" },
      el(doc, "div", { class: "cfg-text" }, el(doc, "label", { for: "comfy-workflow-json", class: "cfg-label", text: "カスタムワークフロー JSON" })),
      el(doc, "div", { class: "cfg-control" }, comfyWorkflowIn)),
    el(doc, "div", { class: "row" }, comfyTestBtn),
    comfyResultBox,
    danbooruSection(doc, invoke, subscribeDanbooru, onError, translateNames),
  );

  m.body.append(presetRow, grid,
    el(doc, "label", { class: "llm-profile-field", text: "外部送信ポリシー" }, policy),
    el(doc, "label", { class: "row" }, mask, "プレイヤー名（主人公の名前）・ユーザーパスを送信前にマスク"),
    el(doc, "label", { class: "llm-profile-field", text: "翻訳・字幕の翻訳先" }, translateLang),
    el(doc, "label", { class: "row" }, warmup, "ゲームを開いたらモデルを先読みする（ローカル接続のみ）"),
    caution, profiles, comfySection, testBox,
  );
  saveBtn.addEventListener("click", async () => {
    if ([...tracked, ...profileControls.map(({ control }) => control), ...comfyTracked].some((ctrl) => ctrl.classList.contains("invalid"))) {
      onError?.(new Error("入力値にエラーがあります。赤枠の項目を確認してください。"));
      return;
    }
    setBusy(true);
    try {
      const saved = await model.save();
      m.close();
      onSaved?.(saved);
    } catch (e) {
      onError?.(e);
    } finally {
      setBusy(false);
    }
  });
  m.foot.append(
    el(doc, "button", { type: "button", id: "llm-cancel", text: "キャンセル", onclick: m.close }),
    saveBtn,
  );
  baseUrlIn.focus?.();
  return { model, modal: m };
}

// ------------------------------------------------------------------ UpdateDialog

function formatBytes(bytes) {
  if (!Number.isFinite(bytes) || bytes < 0) return "";
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KiB`;
  return `${bytes} B`;
}

export function createUpdateModel(invoke, currentVersion = "") {
  const m = {
    status: "idle",
    currentVersion: String(currentVersion ?? ""),
    result: null,
    progress: null,
    error: null,
    busy: false,
    locked: false,
    onProgress(ev) {
      if (!ev) return;
      m.progress = ev;
      if (ev.stage === "applying" || ev.stage === "restarting") {
        m.locked = true;
      }
      if (ev.stage === "restarting") {
        m.status = "restarting";
      }
    },
    async check() {
      if (m.busy) return m.result;
      m.busy = true;
      m.locked = false;
      m.error = null;
      m.progress = null;
      m.status = "checking";
      try {
        const res = await invoke("check_for_updates", {});
        m.result = res;
        if (res?.current_version) m.currentVersion = res.current_version;
        m.status = res?.update_available ? "available" : "up_to_date";
        return res;
      } catch (e) {
        m.status = "error";
        m.error = String(e?.message ?? e);
        throw e;
      } finally {
        m.busy = false;
      }
    },
    async apply() {
      if (!m.result?.update_available || !m.result?.can_self_update) {
        throw new Error("適用可能なアップデートがありません");
      }
      if (m.busy) return null;
      m.busy = true;
      m.locked = false;
      m.error = null;
      m.status = "applying";
      try {
        const res = await invoke("apply_update", { tag_name: m.result.tag_name });
        m.locked = false;
        m.status = res?.restarting ? "restarting" : "up_to_date";
        return res;
      } catch (e) {
        m.locked = false;
        m.status = "error";
        m.error = String(e?.message ?? e);
        throw e;
      } finally {
        m.busy = false;
      }
    },
    async cancel() {
      return invoke("cancel_update", {});
    },
    async openReleasePage() {
      if (!m.result?.release_url) return;
      return invoke("open_release_page", { url: m.result.release_url });
    },
  };
  return m;
}

export function showUpdateDialog({
  doc, invoke, currentVersion = "", gameLoaded = false, subscribeProgress, onError,
}) {
  const model = createUpdateModel(invoke, currentVersion);
  let unsub = null;
  const m = openModal(doc, "アップデートを確認", {
    wide: true,
    onClose: () => {
      unsub?.();
      unsub = null;
      if (model.busy && !model.locked) {
        model.cancel().catch(() => {});
      }
    },
  });

  const curVerEl = el(doc, "span", { id: "upd-current-version" });
  const checkBtn = el(doc, "button", { type: "button", id: "upd-check", text: "更新を確認" });
  const statusEl = el(doc, "p", { id: "upd-status", class: "upd-status", role: "status" });
  const metaEl = el(doc, "div", { id: "upd-meta", class: "upd-meta" });
  const notesEl = el(doc, "pre", { id: "upd-notes", class: "upd-notes" });
  const gameWarnEl = el(doc, "p", {
    id: "upd-game-warn",
    class: "upd-warn",
    text: "※ アップデートを実行すると Emuera が再起動します。プレイ中のゲームは先にセーブしてください。",
  });
  const blockEl = el(doc, "p", { id: "upd-block-reason", class: "upd-block" });
  const detailsEl = el(doc, "div", { id: "upd-details", class: "upd-details" }, metaEl, notesEl, gameWarnEl, blockEl);

  const progressText = el(doc, "div", { id: "upd-progress-text", class: "upd-meta" });
  const progressBar = el(doc, "div", { id: "upd-progress-bar", class: "upd-progress-bar" });
  const progressWrap = el(doc, "div", { id: "upd-progress-wrap", class: "upd-progress-wrap" },
    progressText,
    el(doc, "div", { class: "upd-progress-track" }, progressBar),
  );

  const openReleaseBtn = el(doc, "button", { type: "button", id: "upd-open-release", text: "リリースページを開く" });
  const cancelBtn = el(doc, "button", { type: "button", id: "upd-cancel", text: "中断" });
  const closeBtn = el(doc, "button", { type: "button", id: "upd-close", text: "閉じる", onclick: m.close });
  const applyBtn = el(doc, "button", { type: "button", id: "upd-apply", class: "primary", text: "アップデートを実行" });

  const renderState = () => {
    const r = model.result;
    curVerEl.textContent = `現在のバージョン: ${model.currentVersion ? `v${model.currentVersion}` : "確認前"}`;
    checkBtn.disabled = model.busy;

    switch (model.status) {
      case "idle":
        statusEl.textContent = "「更新を確認」ボタンを押すと GitHub Releases の最新バージョンを確認します。（自動更新は行いません）";
        break;
      case "checking":
        statusEl.textContent = "GitHub Releases を確認中…";
        break;
      case "up_to_date":
        statusEl.textContent = r
          ? `お使いのバージョン (v${r.current_version}) は最新です。`
          : "アップデートを適用しました。手動で再起動してください。";
        break;
      case "available":
        statusEl.textContent = `新しいバージョン v${r.latest_version} が利用可能です。アップデートを実行しますか？`;
        break;
      case "applying":
        statusEl.textContent = model.progress?.message || "アップデートを適用中…";
        break;
      case "restarting":
        statusEl.textContent = "アップデートを適用しました。新しいバージョンを再起動しています…";
        break;
      case "error":
        statusEl.textContent = `エラー: ${model.error ?? "不明なエラー"}`;
        break;
    }

    detailsEl.hidden = !r;
    if (r) {
      const parts = [`最新バージョン: ${r.tag_name}`];
      if (r.published_at) parts.push(`公開日: ${r.published_at.slice(0, 10)}`);
      if (r.asset_name && r.asset_size != null) parts.push(`${r.asset_name} (${formatBytes(r.asset_size)})`);
      if (r.expected_sha256) parts.push(`SHA-256: ${r.expected_sha256.slice(0, 16)}…`);
      metaEl.textContent = parts.join(" / ");
      notesEl.textContent = r.release_notes || "リリースノートはありません。";
      gameWarnEl.hidden = !(r.update_available && gameLoaded);
      blockEl.hidden = !(r.update_available && !r.can_self_update);
      blockEl.textContent = r.self_update_block_reason ?? "";
    }

    const showProgress = model.status === "applying" || model.status === "restarting";
    progressWrap.hidden = !showProgress;
    if (showProgress) {
      const ev = model.progress;
      let label = ev?.message ?? "準備中…";
      let pct = 0;
      if (ev?.stage === "downloading" && ev.total_bytes > 0) {
        pct = Math.min(100, Math.round((ev.downloaded_bytes / ev.total_bytes) * 100));
        label += ` (${formatBytes(ev.downloaded_bytes)} / ${formatBytes(ev.total_bytes)}, ${pct}%)`;
      } else if (ev?.stage === "verifying") pct = 100;
      else if (ev?.stage === "extracting") pct = 100;
      else if (ev?.stage === "applying" || ev?.stage === "restarting") pct = 100;
      progressText.textContent = label;
      progressBar.style.width = `${pct}%`;
    }

    openReleaseBtn.hidden = !r?.release_url;
    cancelBtn.hidden = !(model.busy && !model.locked);
    closeBtn.disabled = model.locked;
    const headX = m.box.children?.[0]?.children?.[1];
    if (headX) headX.disabled = model.locked;
    closeBtn.textContent = r?.update_available && !model.busy ? "今はしない" : "閉じる";
    applyBtn.hidden = !r?.update_available;
    applyBtn.disabled = !(r?.can_self_update && !model.busy);
  };

  if (subscribeProgress) {
    unsub = subscribeProgress((ev) => {
      model.onProgress(ev);
      renderState();
    });
  }

  checkBtn.addEventListener("click", async () => {
    renderState();
    const p = model.check();
    renderState();
    try {
      await p;
    } catch (e) {
      onError?.(e);
    } finally {
      renderState();
    }
  });

  applyBtn.addEventListener("click", async () => {
    const p = model.apply();
    renderState();
    try {
      const res = await p;
      if (res && !res.restarting) {
        statusEl.textContent = `v${res.updated_version} を適用しました。Emuera を手動で再起動してください。`;
      }
    } catch (e) {
      onError?.(e);
    } finally {
      renderState();
    }
  });

  cancelBtn.addEventListener("click", () => {
    model.cancel().catch(() => {});
  });

  openReleaseBtn.addEventListener("click", () => {
    model.openReleasePage().catch((e) => onError?.(e));
  });

  m.body.append(
    el(doc, "div", { class: "upd-head-row" }, curVerEl, checkBtn),
    statusEl,
    detailsEl,
    progressWrap,
  );
  m.foot.append(
    openReleaseBtn,
    el(doc, "span", { class: "spacer" }),
    cancelBtn,
    closeBtn,
    applyBtn,
  );
  renderState();
  checkBtn.focus?.();
  return { model, modal: m };
}
