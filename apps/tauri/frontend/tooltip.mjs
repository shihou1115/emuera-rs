// EM+EE tooltip rendering: TOOLTIP_FORMAT (.NET TextFormatFlags subset) and TOOLTIP_IMG
// (`<img src=...>` / `<br>` inside the tooltip text). Everything is built from DOM nodes
// (textContent / setAttribute), never innerHTML, so tooltip text cannot inject markup.
import { spriteAssetUrl } from "./renderer.mjs";

const MAX_IMG_PX = 2048;

/** Alignment / wrapping CSS for a TOOLTIP_FORMAT value (TextFormatFlags: 1=center, 2=right, 0x20=single line). */
export function tooltipFormatStyle(format = 0) {
  const f = Number.isFinite(format) ? Math.trunc(format) : 0;
  const horiz = f & 3;
  return {
    textAlign: horiz === 1 ? "center" : horiz === 2 ? "right" : "left",
    whiteSpace: (f & 0x20) !== 0 ? "pre" : "pre-wrap",
  };
}

function attr(tag, name) {
  const re = new RegExp(`\\b${name}\\s*=\\s*(?:'([^']*)'|"([^"]*)"|([^\\s>]+))`, "i");
  const m = re.exec(tag);
  return m ? (m[1] ?? m[2] ?? m[3] ?? "") : null;
}

function px(v) {
  if (v == null) return null;
  const n = Number.parseInt(v, 10);
  return Number.isFinite(n) && n > 0 ? Math.min(n, MAX_IMG_PX) : null;
}

/** Split tooltip text into `text` / `br` / `img` parts. Unknown tags stay literal text. */
export function parseTooltipParts(text) {
  const parts = [];
  const re = /<br\s*\/?>|<img\b[^>]*>/gi;
  let last = 0, m;
  const s = String(text ?? "");
  while ((m = re.exec(s))) {
    if (m.index > last) parts.push({ kind: "text", text: s.slice(last, m.index) });
    if (/^<br/i.test(m[0])) parts.push({ kind: "br" });
    else {
      const src = attr(m[0], "src");
      if (src) parts.push({ kind: "img", src, width: px(attr(m[0], "width")), height: px(attr(m[0], "height")) });
      else parts.push({ kind: "text", text: m[0] });
    }
    last = m.index + m[0].length;
  }
  if (last < s.length) parts.push({ kind: "text", text: s.slice(last) });
  return parts;
}

/** Fill `el` with the tooltip content. Returns the parts rendered (for tests). */
export function renderTooltipContent(doc, el, text, tip = {}, ctx = {}) {
  el.textContent = "";
  const fmt = tooltipFormatStyle(tip.custom ? tip.format : 0);
  el.style.textAlign = fmt.textAlign;
  el.style.whiteSpace = fmt.whiteSpace;
  if (!(tip.custom && tip.img_mode)) {
    el.textContent = text;
    return [{ kind: "text", text }];
  }
  const parts = parseTooltipParts(text);
  for (const p of parts) {
    if (p.kind === "text") el.appendChild(doc.createTextNode(p.text));
    else if (p.kind === "br") el.appendChild(doc.createElement("br"));
    else {
      const img = doc.createElement("img");
      img.src = spriteAssetUrl(ctx.assetBaseUrl ?? "", p.src, 0, ctx.assetVersion ?? 0);
      img.alt = "";
      if (p.width) img.style.width = `${p.width}px`;
      if (p.height) img.style.height = `${p.height}px`;
      img.style.verticalAlign = "middle";
      el.appendChild(img);
    }
  }
  return parts;
}