// screen-translation.mjs — paints translations over the game text on screen. The engine, the log and
// the button values are never touched: only the text spans (`.game-text`) of visible rows change.

const STORAGE_PREFIX = "emuera.screen-translation.";
const MAX_CACHE = 4000;
const MAX_LINES = 40;
const MAX_CHARS = 1000; // per request; the backend accepts up to 1200
const MAX_ATTEMPTS = 2;
const NUM = "\u0001";

// Padding, menu keys, gauges and rules stay on screen as they are and split a row into cells.
const SEPARATOR = /([ \u3000]{2,}|^[ \u3000]+|[ \u3000]+$|[ \u3000]*[[［][ \u3000]*\d+[ \u3000]*[\]］][ \u3000]*(?:[-－:：][ \u3000]*)?|[\u2500-\u25ff=＝_＿*＊~-]{3,}|[|｜])/u;
const KANA = /[\p{Script=Hiragana}\p{Script=Katakana}]/u;
const LETTERS = /\p{L}/u;

/** Whether `text` has something to translate into `lang` (false when it is already in it). */
export function needsScreenTranslation(text, lang) {
  if (!LETTERS.test(text)) return false;
  if (/^[^\p{L}]*[A-Z]{1,4}[^\p{L}]*$/u.test(text)) return false; // HP, TSP, ...
  switch (String(lang).toLowerCase().split("-")[0]) {
    // "の" alone is also used as decoration in Chinese text.
    case "ja": return !KANA.test(text.replaceAll("の", ""));
    case "ko": return !/\p{Script=Hangul}/u.test(text);
    case "en": return /[^\P{L}\p{Script=Latin}]/u.test(text);
    default: return true;
  }
}

const isWide = (ch) => /[\u1100-\u115f\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe6f\uff00-\uff60\uffe0-\uffe6]/.test(ch);
const columns = (text) => [...text].reduce((n, ch) => n + (isWide(ch) ? 2 : 1), 0);

/** Replace the translatable cells of one text span, keeping later columns where they were.
 * `followed`: more text of the same item comes right after this span. */
export function composeCells(raw, lang, lookup, followed = false) {
  const cells = raw.split(SEPARATOR);
  let out = "";
  let grown = 0;
  cells.forEach((cell, i) => {
    if (i % 2 === 0) {
      const value = needsScreenTranslation(cell, lang) ? lookup(cell) : undefined;
      if (value === undefined) { out += cell; return; }
      out += value;
      grown += columns(value) - columns(cell);
    } else if (grown && out && /^[ \u3000]+$/.test(cell)) {
      const last = !followed && cells.slice(i + 1).every((rest) => !rest);
      const width = columns(cell);
      const next = last ? Math.min(width, Math.max(0, width - grown)) : Math.max(1, width - grown);
      grown -= width - next;
      out += " ".repeat(next);
    } else out += cell;
  });
  return out;
}

const digitRuns = (text) => text.match(/\d+/g) ?? [];

/** Cache entry of a translation. A number that maps one to one is reused for any other number. */
export function translationEntry(source, value) {
  const from = digitRuns(source);
  const to = digitRuns(value);
  const reusable = from.length > 0 && from.length === to.length && new Set(from).size === from.length
    && from.every((n) => to.includes(n)) && !/\d(?:st|nd|rd|th)\b/i.test(value);
  if (!reusable) return [source, value];
  return [source.replace(/\d+/g, NUM), value.replace(/\d+/g, (n) => NUM + from.indexOf(n) + NUM)];
}

export function lookupTranslation(cache, source) {
  const exact = cache.get(source);
  if (exact !== undefined) return exact;
  const numbers = digitRuns(source);
  if (!numbers.length) return undefined;
  return cache.get(source.replace(/\d+/g, NUM))?.replace(/\u0001(\d+)\u0001/g, (_, i) => numbers[i]);
}

export function createScreenTranslation(viewport, { island, storage } = {}) {
  const painted = new Map(); // span -> { raw, shown }
  const hosts = new Map(); // .btn / .seg -> width before translation
  const attempts = new Map();
  let cache = new Map();
  let cacheKey = "";
  let lang = "ja";
  let dirty = false;

  const lookup = (source) => lookupTranslation(cache, source);

  function save() {
    if (!dirty || !cacheKey) return;
    dirty = false;
    const write = () => storage?.setItem(STORAGE_PREFIX + cacheKey, JSON.stringify([...cache]));
    try { write(); } catch {
      // Out of space: give up the other games' translations rather than this one's.
      try {
        for (const key of Object.keys(storage)) {
          if (key.startsWith(STORAGE_PREFIX) && key !== STORAGE_PREFIX + cacheKey) storage.removeItem(key);
        }
        write();
      } catch { /* the translations stay in memory */ }
    }
  }

  /** Use the saved translations of this game and language. */
  function open(game, nextLang) {
    const key = `${game ?? ""}|${nextLang}`;
    if (key === cacheKey) return;
    save();
    cacheKey = key;
    lang = nextLang;
    attempts.clear();
    cache = new Map();
    try {
      const saved = JSON.parse(storage?.getItem(STORAGE_PREFIX + key) ?? "[]");
      cache = new Map(saved.filter((e) => Array.isArray(e) && typeof e[0] === "string" && typeof e[1] === "string"));
    } catch { /* unreadable: start empty */ }
  }

  function restore(el, { raw }) {
    if (el.textContent !== raw) el.textContent = raw;
    painted.delete(el);
    const host = el.parentNode;
    if (hosts.delete(host)) host.style.transform = host.style.transformOrigin = "";
  }

  function reset() {
    for (const [el, record] of painted) restore(el, record);
    hosts.clear();
    save();
  }

  function visibleSpans() {
    const box = viewport.getBoundingClientRect();
    const spans = [];
    for (const chunk of viewport.querySelectorAll(".line-chunk")) {
      const rect = chunk.getBoundingClientRect();
      if (rect.bottom > box.top && rect.top < box.bottom) spans.push(...chunk.querySelectorAll(".game-text"));
    }
    if (island && !island.hidden) spans.push(...island.querySelectorAll(".game-text"));
    return spans.filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width && r.height && r.bottom > box.top && r.top < box.bottom && r.right > box.left && r.left < box.right;
    });
  }

  /** Fixed-coordinate text may use the free space to its right, but must not cover the next item. */
  function fit(host) {
    const original = hosts.get(host);
    const row = host.parentNode;
    if (!original || !row?.classList.contains("positioned")) return;
    let next = host.nextSibling;
    while (next && !next.textContent.trim() && !next.querySelector("img, .shape-wrap")) next = next.nextSibling;
    const limit = next ? next.offsetLeft - 4 : (row.closest(".em-div-box") ?? row).clientWidth;
    const room = limit - host.offsetLeft > 8 ? limit - host.offsetLeft : original;
    const width = host.offsetWidth;
    host.style.transformOrigin = "left center";
    host.style.transform = width > room ? `scaleX(${room / width})` : "";
  }

  /** Paint every known translation. Returns the visible spans' original texts. */
  function refresh() {
    const spans = visibleSpans();
    const seen = new Set(spans);
    for (const [el, record] of painted) if (!seen.has(el)) restore(el, record);
    const raws = [];
    const changes = [];
    for (const el of spans) {
      const record = painted.get(el);
      const raw = record?.raw ?? el.textContent;
      raws.push(raw);
      const shown = composeCells(raw, lang, lookup, !!el.nextSibling);
      if (shown !== (record?.shown ?? raw)) changes.push({ el, raw, shown });
    }
    // Measure, write, measure: one layout pass each however many spans change.
    for (const { el } of changes) if (!hosts.has(el.parentNode)) hosts.set(el.parentNode, el.parentNode.offsetWidth);
    for (const { el, raw, shown } of changes) {
      el.textContent = shown;
      painted.set(el, { raw, shown });
    }
    for (const host of new Set(changes.map(({ el }) => el.parentNode))) fit(host);
    return raws;
  }

  function missing(raws) {
    const cells = raws.flatMap((raw) => raw.split(SEPARATOR).filter((_, i) => i % 2 === 0));
    const letters = cells.filter((cell) => LETTERS.test(cell));
    const kana = letters.filter((cell) => KANA.test(cell.replaceAll("の", ""))).length;
    const sameLanguage = lang === "ja" && letters.length > 0 && kana >= letters.length * 0.3;
    const lines = sameLanguage ? [] : letters.filter((cell) => needsScreenTranslation(cell, lang)
      && lookup(cell) === undefined && (attempts.get(cell) ?? 0) < MAX_ATTEMPTS && [...cell].length <= MAX_CHARS);
    return { sameLanguage, lines };
  }

  /** The visible cells still without a translation, as one request. */
  function batch() {
    const found = missing(refresh());
    const lines = [];
    const shapes = new Set();
    let room = MAX_CHARS;
    for (const cell of found.lines) {
      const shape = cell.replace(/\d+/g, NUM);
      const length = [...cell].length;
      if (shapes.has(shape) || lines.length >= MAX_LINES || length > room) continue;
      shapes.add(shape);
      lines.push(cell);
      room -= length;
    }
    const accepted = new Map();
    function accept(text, final = false) {
      const records = text.split(/\r?\n/);
      if (!final) records.pop();
      let added = false;
      for (const record of records) {
        const match = record.match(/^\s*(\d+)\s*[|｜]\s*(.+)$/u);
        const source = match && lines[Number(match[1]) - 1];
        const value = match?.[2].trim();
        if (!source || !value || accepted.has(source) || value.length > source.length * 8 + 80) continue;
        accepted.set(source, value);
        const [key, entry] = translationEntry(source, value);
        cache.delete(key);
        cache.set(key, entry);
        if (cache.size > MAX_CACHE) cache.delete(cache.keys().next().value);
        added = dirty = true;
      }
      if (final) {
        for (const line of lines) if (!accepted.has(line)) attempts.set(line, (attempts.get(line) ?? 0) + 1);
        save();
      }
      if (added) refresh();
      return [...accepted.values()].join("\n");
    }
    /** Whether the screen still shows a line this request has not delivered. */
    function wanted() {
      const now = new Set(missing(refresh()).lines);
      return lines.some((line) => !accepted.has(line) && now.has(line));
    }
    return { lines, accept, wanted, sameLanguage: found.sameLanguage };
  }

  /** Forget translations containing one of `terms` (all of them without `terms`). */
  function forget(terms) {
    const words = terms?.map((t) => t.toLowerCase());
    for (const key of [...cache.keys()]) {
      if (!words || words.some((w) => key.toLowerCase().includes(w))) cache.delete(key);
    }
    attempts.clear();
    dirty = true;
    save();
  }

  return { open, refresh, batch, reset, forget };
}
