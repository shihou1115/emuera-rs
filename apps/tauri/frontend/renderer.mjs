// renderer.mjs — pure console state / geometry helpers + a small DOM adapter.
// No Tauri / window globals are touched at import time; everything is testable in Node.

export const FONT_BOLD = 1;
export const FONT_ITALIC = 2;
export const FONT_UNDERLINE = 4;
export const FONT_STRIKEOUT = 8;

export function rgbCss(c, fallback = "#000") {
  if (!c || typeof c.r !== "number") return fallback;
  return `rgb(${c.r}, ${c.g}, ${c.b})`;
}

export function defaultTooltip() {
  return {
    fore_color: { r: 0, g: 0, b: 0 },
    back_color: { r: 255, g: 255, b: 225 },
    delay_ms: 500,
    duration_ms: 5000,
  };
}

export function createConsoleState() {
  return {
    lines: [],
    title: "",
    bgColor: null,
    tooltip: defaultTooltip(),
    cbg: { layers: [], has_button_map: false },
    animeTimerMs: 0,
    debugLog: "",
    version: 0,
    textBox: "",
    textBoxVersion: 0,
    bgImages: [],
    htmlIsland: [],
  };
}

/** Build a fresh state from a SessionSnapshot. */
export function stateFromSnapshot(snapshot) {
  const s = createConsoleState();
  if (!snapshot) return s;
  s.lines = Array.isArray(snapshot.lines) ? snapshot.lines.slice() : [];
  s.title = snapshot.title ?? "";
  s.bgColor = snapshot.bg_color ?? null;
  if (snapshot.tooltip) s.tooltip = snapshot.tooltip;
  if (snapshot.cbg) s.cbg = snapshot.cbg;
  s.animeTimerMs = snapshot.anime_timer_ms ?? 0;
  s.bgImages = Array.isArray(snapshot.bg_images) ? snapshot.bg_images.slice() : [];
  s.htmlIsland = Array.isArray(snapshot.html_island) ? snapshot.html_island.slice() : [];
  return s;
}

/** Remove the last `count` logical lines together with their wrapped continuation rows. */
export function removeLogicalLines(lines, count) {
  let remaining = count;
  while (remaining > 0 && lines.length > 0) {
    const row = lines.pop();
    if (row.is_logical_line) remaining -= 1;
  }
}

/**
 * Apply FrontendEvents. Returns a new state with an independent rows array, leaving the input untouched.
 * `maxLog` (<=0 or undefined means unlimited) caps the number of retained rows.
 */
/** Debug-mode DEBUGPRINT text kept on the frontend (older half dropped when exceeded). */
const DEBUG_LOG_MAX_CHARS = 1 << 20;

export function applyFrontendEvents(state, events, maxLog) {
  const next = { ...state, version: (state.version ?? 0) + 1 };
  const writableLines = () => {
    if (next.lines === state.lines) next.lines = state.lines.slice();
    return next.lines;
  };
  for (const ev of events ?? []) {
    if (ev === "ClearDisplay") {
      next.lines = [];
    } else if (ev === "DebugClear") {
      next.debugLog = "";
    } else if (ev && typeof ev === "object") {
      if ("PrintLines" in ev) {
        if (ev.PrintLines.length) {
          const lines = writableLines();
          for (const line of ev.PrintLines) lines.push(line);
        }
      } else if ("ClearLines" in ev) {
        if (ev.ClearLines > 0 && next.lines.length) removeLogicalLines(writableLines(), ev.ClearLines);
      } else if ("ReuseLastLine" in ev) {
        const lines = writableLines();
        if (lines.length > 0) lines[lines.length - 1] = ev.ReuseLastLine;
        else lines.push(ev.ReuseLastLine);
      } else if ("SetTitle" in ev) {
        next.title = ev.SetTitle;
      } else if ("SetBgColor" in ev) {
        next.bgColor = ev.SetBgColor;
      } else if ("SetTooltipStyle" in ev) {
        next.tooltip = ev.SetTooltipStyle;
      } else if ("DebugPrint" in ev) {
        next.debugLog = (next.debugLog ?? "") + ev.DebugPrint;
        if (next.debugLog.length > DEBUG_LOG_MAX_CHARS) next.debugLog = next.debugLog.slice(-DEBUG_LOG_MAX_CHARS / 2);
      } else if ("UpdateCbg" in ev) {
        next.cbg = ev.UpdateCbg;
      } else if ("SetAnimeTimer" in ev) {
        next.animeTimerMs = ev.SetAnimeTimer;
      } else if ("MoveTextBox" in ev) {
        // EM+EE MOVETEXTBOX [x, y, width] (bottom-left origin) / RESUMETEXTBOX (null).
        next.textBoxPlace = Array.isArray(ev.MoveTextBox) ? ev.MoveTextBox.slice(0, 3) : null;
      } else if ("SetTextBox" in ev) {
        next.textBox = ev.SetTextBox;
        next.textBoxVersion = (next.textBoxVersion ?? 0) + 1;
      } else if ("UpdateBgImages" in ev) {
        next.bgImages = Array.isArray(ev.UpdateBgImages) ? ev.UpdateBgImages.slice() : [];
      } else if ("UpdateHtmlIsland" in ev) {
        next.htmlIsland = Array.isArray(ev.UpdateHtmlIsland) ? ev.UpdateHtmlIsland.slice() : [];
      }
    }
  }
  if (maxLog > 0 && next.lines.length > maxLog) {
    const start = Math.trunc(next.lines.length - maxLog);
    if (next.lines === state.lines) next.lines = state.lines.slice(start);
    else {
      next.lines.copyWithin(0, start);
      next.lines.length -= start;
    }
  } else {
    writableLines();
  }
  return next;
}

// ---------------------------------------------------------------- asset URLs

export function spriteAssetUrl(assetBaseUrl, name, tickMs = 0, assetVersion = 0) {
  return `${assetBaseUrl}/sprite/${encodeURIComponent(name)}?t=${tickMs}&v=${assetVersion}`;
}

export function graphicsAssetUrl(assetBaseUrl, id, assetVersion = 0) {
  return `${assetBaseUrl}/graphics/${id}?v=${assetVersion}`;
}

// ---------------------------------------------------------------- part helpers

export function fontStyleCss(fontStyle = 0, fontName, fontSize) {
  const css = {};
  if (fontStyle & FONT_BOLD) css["font-weight"] = "bold";
  if (fontStyle & FONT_ITALIC) css["font-style"] = "italic";
  const deco = [];
  if (fontStyle & FONT_UNDERLINE) deco.push("underline");
  if (fontStyle & FONT_STRIKEOUT) deco.push("line-through");
  if (deco.length) css["text-decoration"] = deco.join(" ");
  if (fontName) {
    const safeFont = String(fontName).replace(/["\\\r\n]/g, "");
    if (safeFont) css["font-family"] = `"${safeFont}", var(--font-family)`;
  }
  if (Number.isFinite(fontSize) && fontSize > 0) css["font-size"] = `${fontSize}px`;
  return css;
}

export function lineAlignCss(align) {
  return { Left: "left", Center: "center", Right: "right" }[align] ?? "left";
}

export function partKind(part) {
  if (part && typeof part === "object") {
    if ("Text" in part) return "Text";
    if ("Image" in part) return "Image";
    if ("Shape" in part) return "Shape";
    if ("Div" in part) return "Div";
  }
  return null;
}

export function partPlainText(part) {
  switch (partKind(part)) {
    case "Text":
      return part.Text.text;
    case "Image":
      return part.Image.missing ? part.Image.alt_text : "";
    case "Shape":
      return part.Shape.kind === "Error" ? (part.Shape.alt_text ?? "") : "";
    case "Div": {
      const children = part.Div.children ?? [];
      return children.map((line) => linePlainText(line)).join("\n");
    }
    default:
      return "";
  }
}

export function linePlainText(line) {
  return (line.buttons ?? []).map((b) => (b.parts ?? []).map(partPlainText).join("")).join("");
}

/** Plain log text: wrapped continuation rows are joined to their logical line. */
export function extractPlainLog(lines) {
  const out = [];
  let cur = null;
  for (const line of lines ?? []) {
    const text = linePlainText(line);
    if (line.is_logical_line || cur === null) {
      if (cur !== null) out.push(cur);
      cur = text;
    } else {
      cur += text;
    }
  }
  if (cur !== null) out.push(cur);
  return out.join("\n");
}

/** Geometry of an ImagePart (GDI+ negative dest sizes become CSS flips). */
export function imagePartGeometry(img) {
  const w = img.dest_w ?? 0;
  const h = img.dest_h ?? 0;
  const left = (img.dest_x ?? 0) + Math.min(0, w);
  const top = (img.dest_y ?? 0) + Math.min(0, h);
  const sx = w < 0 ? -1 : 1;
  const sy = h < 0 ? -1 : 1;
  return {
    left,
    top,
    width: Math.abs(w),
    height: Math.abs(h),
    transform: sx === 1 && sy === 1 ? "" : `scale(${sx}, ${sy})`,
    flipX: sx === -1,
    flipY: sy === -1,
  };
}

export function shapePartGeometry(shape, lineHeight = 0) {
  const kind = shape.kind;
  const geo = { kind, width: shape.width ?? 0, height: lineHeight };
  if (kind === "Space") return geo;
  if (kind === "Rect") {
    geo.rect = { x: shape.rect_x ?? 0, y: shape.rect_y ?? 0, w: shape.rect_w ?? 0, h: shape.rect_h ?? 0 };
    return geo;
  }
  geo.alt = shape.alt_text ?? "";
  return geo;
}

/**
 * CBG layer CSS geometry. C# coordinates are bottom-left anchored: row 0 of the
 * button map sits at the client bottom (`top = clientHeight - height + y + dy`).
 */
export function cbgLayerGeometry(layer, clientHeight, size = null) {
  const [dx, dy] = layer.dest_base_pos ?? [0, 0];
  const width = size?.width ?? layer.width ?? 0;
  const height = size?.height ?? layer.height ?? 0;
  const left = (layer.x ?? 0) + dx;
  const top = clientHeight - height + (layer.y ?? 0) + dy;
  return { left, top, bottom: -((layer.y ?? 0) + dy), width, height, zdepth: layer.zdepth ?? 0 };
}

/**
 * Extract asset URLs from `CbgLayerKind` (C1 parity: serde externally tagged struct variants
 * `{ Sprite: { name, button_name } }` and `{ Graphics: { id } }`).
 */
export function cbgLayerUrls(layer, assetBaseUrl, tickMs, assetVersion) {
  const k = layer?.kind ?? {};
  if (k.Graphics != null) {
    const id = typeof k.Graphics === "object" ? k.Graphics.id : k.Graphics;
    return { normal: id != null ? graphicsAssetUrl(assetBaseUrl, id, assetVersion) : null, hover: null };
  }
  if (k.Sprite != null) {
    const s = k.Sprite;
    if (typeof s === "string") {
      return { normal: spriteAssetUrl(assetBaseUrl, s, tickMs, assetVersion), hover: null };
    }
    return {
      normal: s.name ? spriteAssetUrl(assetBaseUrl, s.name, tickMs, assetVersion) : null,
      hover: s.button_name ? spriteAssetUrl(assetBaseUrl, s.button_name, tickMs, assetVersion) : null,
    };
  }
  return { normal: null, hover: null };
}

/** zdepth > 0 → background (behind text), zdepth < 0 → foreground (above), 0 → background. */
export function splitCbgLayers(cbg) {
  const layers = cbg?.layers ?? [];
  const bg = layers.filter((l) => (l.zdepth ?? 0) >= 0).sort((a, b) => b.zdepth - a.zdepth);
  const fg = layers.filter((l) => (l.zdepth ?? 0) < 0).sort((a, b) => b.zdepth - a.zdepth);
  return { background: bg, foreground: fg };
}

/** Tooltip text for the hovered CBG button (`EmueraConsole.cs:1306-1317`). */
export function cbgButtonTooltip(cbg, cbgHit) {
  if (cbgHit == null || cbgHit <= 0) return null;
  for (const layer of cbg?.layers ?? []) {
    if (layer.is_button && layer.button_value === cbgHit && layer.tooltip) {
      return layer.tooltip;
    }
  }
  return null;
}

export function buttonInputText(button) {
  return button.is_integer ? String(button.input_int) : (button.input_str ?? "");
}

// ---------------------------------------------------------------- DOM adapter

function applyCss(el, css) {
  for (const [k, v] of Object.entries(css)) el.style.setProperty(k, v);
}

/**
 * TextRenderer.DrawText runs without ExpandTabs, so `\t` has zero advance width;
 * Chromium expands `\t` inside `white-space: pre`, so strip tabs in TextRenderer mode.
 */
function displayText(text, ctx) {
  const s = String(text ?? "");
  return String(ctx?.textDrawingMode ?? "TEXTRENDERER").toUpperCase() === "TEXTRENDERER"
    ? s.replaceAll("\t", "")
    : s;
}

/** Convert a MixedNum value to pixels given a font size. */
function mixedNumToPx(mixed, fontSize) {
  if (!mixed || typeof mixed.num !== "number") return 0;
  return mixed.is_px ? mixed.num : (mixed.num * fontSize) / 100;
}

/** Convert a Sides object to per-side pixel values. */
function sidesToPx(sides, fontSize) {
  const fs = fontSize ?? 16;
  return {
    top: mixedNumToPx(sides?.top, fs),
    right: mixedNumToPx(sides?.right, fs),
    bottom: mixedNumToPx(sides?.bottom, fs),
    left: mixedNumToPx(sides?.left, fs),
  };
}

/** Build the DOM for one display row. `ctx`: { doc, assetBaseUrl, assetVersion, tickMs, lineHeight,
 * focusColor, onButtonClick, onTooltip }. */
export function buildLineElement(line, ctx) {
  const doc = ctx.doc;
  const row = doc.createElement("div");
  const buttons = line.buttons ?? [];
  const positioned = buttons.length > 0 && buttons.every((b) => typeof b.point_x === "number" && b.point_x >= 0);
  row.className = positioned ? "line positioned" : "line";
  row.style.textAlign = lineAlignCss(line.align);
  if (ctx.lineHeight) row.style.minHeight = `${ctx.lineHeight}px`;

  for (const button of buttons) {
    const bEl = doc.createElement("span");
    bEl.className = button.is_button ? "btn" : "seg";
    if (button.is_button) {
      if (button.is_integer) {
        bEl.dataset.btnIsInt = "1";
        bEl.dataset.btnInt = String(button.input_int);
      } else {
        bEl.dataset.btnIsInt = "0";
        bEl.dataset.btnStr = button.input_str ?? "";
      }
    }
    if (positioned) bEl.style.left = `${button.point_x}px`;

    const hoverSetters = [];
    for (const part of button.parts ?? []) {
      const kind = partKind(part);
      if (kind === "Text") {
        const p = part.Text;
        const s = doc.createElement("span");
        const colorChanged = !!(p.color_changed || p.style?.color_changed);
        s.className = colorChanged ? "txt" : "txt use-log-color";
        s.className += " game-text";
        s.textContent = displayText(p.text, ctx);
        const color = rgbCss(p.style?.color);
        s.style.color = color;
        applyCss(s, fontStyleCss(p.style?.font_style, p.style?.font_name, p.style?.font_size));
        if (button.is_button) {
          // L4 parity: C# always uses Style.ButtonColor on hover.
          const hoverColor = rgbCss(p.style?.button_color, ctx.focusColor);
          hoverSetters.push((on) => (s.style.color = on ? hoverColor : color));
        }
        bEl.appendChild(s);
      } else if (kind === "Image") {
        const p = part.Image;
        if (p.missing) {
          const s = doc.createElement("span");
          s.className = "txt";
          s.textContent = p.alt_text;
          bEl.appendChild(s);
          continue;
        }
        const g = imagePartGeometry(p);
        const wrap = doc.createElement("span");
        wrap.className = "img-wrap";
        wrap.style.width = `${p.width}px`;
        if (ctx.lineHeight) wrap.style.height = `${ctx.lineHeight}px`;
        const img = doc.createElement("img");
        img.className = "img-part";
        img.alt = p.alt_text ?? "";
        img.draggable = false;
        img.loading = "lazy";
        img.dataset.sprite = p.resource_name;
        img.dataset.spriteTick = ctx.tickMs ?? 0;
        if (!ctx.deferLineSprites) refreshLineSprite(img, ctx);
        Object.assign(img.style, {
          left: `${g.left}px`,
          top: `${g.top}px`,
          width: `${g.width}px`,
          height: `${g.height}px`,
        });
        if (g.transform) img.style.transform = g.transform;
        if (button.is_button && p.button_resource_name) {
          img.dataset.hoverSprite = p.button_resource_name;
          hoverSetters.push((on) => {
            if (on) img.dataset.hovering = "1";
            else delete img.dataset.hovering;
            if (img.dataset.spriteHidden !== "1") refreshLineSprite(img, ctx);
          });
          img.addEventListener("error", () => {
            if (img.dataset.spriteHidden !== "1" && img.dataset.hovering === "1"
              && img.dataset.hoverMissing !== "1") {
              img.dataset.hoverMissing = "1";
              refreshLineSprite(img, ctx);
            }
          });
        }
        wrap.appendChild(img);
        bEl.appendChild(wrap);
      } else if (kind === "Shape") {
        const p = part.Shape;
        const g = shapePartGeometry(p, ctx.lineHeight);
        if (g.kind === "Error") {
          const s = doc.createElement("span");
          s.className = "txt shape-error";
          s.textContent = g.alt;
          bEl.appendChild(s);
        } else {
          const wrap = doc.createElement("span");
          wrap.className = "shape-wrap";
          wrap.style.width = `${g.width}px`;
          if (ctx.lineHeight) wrap.style.height = `${ctx.lineHeight}px`;
          if (g.kind === "Rect" && p.visible !== false) {
            const r = doc.createElement("span");
            r.className = "shape-rect";
            const color = rgbCss(p.color);
            Object.assign(r.style, {
              left: `${g.rect.x}px`,
              top: `${g.rect.y}px`,
              width: `${g.rect.w}px`,
              height: `${g.rect.h}px`,
              backgroundColor: color,
            });
            if (button.is_button) {
              const hc = rgbCss(p.button_color, ctx.focusColor);
              hoverSetters.push((on) => (r.style.backgroundColor = on ? hc : color));
            }
            wrap.appendChild(r);
          }
          bEl.appendChild(wrap);
        }
      } else if (kind === "Div") {
        const p = part.Div;
        const fontSize = ctx.fontSize ?? 16;
        // EE ConsoleDivPart 準拠:
        // - SetWidth が空 = 行内の幅 0。relative div は文字位置を進めず、同じ行の div はすべて
        //   同じ「現在位置」を原点に (xpos, ypos) だけずらして描かれる。
        // - width×height は外枠。DrawTo は margin → border → padding の順に内側へ縮める (border-box)。
        const div = doc.createElement("div");
        div.className = "em-div";
        div.style.position = "absolute";
        div.style.left = `${p.xpos ?? 0}px`;
        div.style.top = `${p.ypos ?? 0}px`;
        div.style.width = `${p.width ?? 0}px`;
        div.style.height = `${p.height ?? 0}px`;
        const rawZ = -(p.depth ?? 0);
        const z = Math.max(-2147483647, Math.min(2147483647, rawZ === 0 ? 0 : rawZ));
        div.style.zIndex = String(z);

        // Box model
        const bm = p.box_model ?? {};
        const margin = sidesToPx(bm.margin, fontSize);
        const padding = sidesToPx(bm.padding, fontSize);
        const borderWidth = sidesToPx(bm.border_width, fontSize);
        const borderRadius = sidesToPx(bm.border_radius, fontSize);

        // margin は外枠の内側の余白 (枠線・背景はその内側に描く)。
        // 透明・非ボタンの div はクリックを後ろのボタンへ通す (eraFL の重なる透明 div 対応)。
        const box = doc.createElement("div");
        const isHitBox = Boolean(
          bm.background_color || bm.hover_background_color || button.is_button || button.title,
        );
        box.className = isHitBox ? "em-div-box em-div-hit" : "em-div-box";
        box.style.position = "absolute";
        box.style.top = `${margin.top}px`;
        box.style.right = `${margin.right}px`;
        box.style.bottom = `${margin.bottom}px`;
        box.style.left = `${margin.left}px`;
        box.style.boxSizing = "border-box";

        box.style.paddingTop = `${padding.top}px`;
        box.style.paddingRight = `${padding.right}px`;
        box.style.paddingBottom = `${padding.bottom}px`;
        box.style.paddingLeft = `${padding.left}px`;

        box.style.borderStyle = "solid";
        box.style.borderWidth = `${borderWidth.top}px ${borderWidth.right}px ${borderWidth.bottom}px ${borderWidth.left}px`;

        const bc = bm.border_color ?? {};
        box.style.borderTopColor = bc.top ? rgbCss(bc.top) : "transparent";
        box.style.borderRightColor = bc.right ? rgbCss(bc.right) : "transparent";
        box.style.borderBottomColor = bc.bottom ? rgbCss(bc.bottom) : "transparent";
        box.style.borderLeftColor = bc.left ? rgbCss(bc.left) : "transparent";

        // Border radius: top-left=top, top-right=right, bottom-right=bottom, bottom-left=left
        box.style.borderTopLeftRadius = `${borderRadius.top}px`;
        box.style.borderTopRightRadius = `${borderRadius.right}px`;
        box.style.borderBottomRightRadius = `${borderRadius.bottom}px`;
        box.style.borderBottomLeftRadius = `${borderRadius.left}px`;

        if (bm.background_color) {
          box.style.backgroundColor = rgbCss(bm.background_color);
        }
        // VVII 版 Emuera.NET の div は中身を切り取らない。
        if (!p.vvii) box.style.overflow = "hidden";
        // VVII: hover-background-color はボタンにカーソルが乗っている間だけ背景を塗る。
        if (bm.hover_background_color && button.is_button) {
          const base = box.style.backgroundColor;
          const hover = rgbCss(bm.hover_background_color);
          hoverSetters.push((on) => (box.style.backgroundColor = on ? hover : base));
        }

        for (const childLine of p.children ?? []) {
          box.appendChild(buildLineElement(childLine, ctx));
        }
        div.appendChild(box);

        if (p.display === "AbsoluteLeftTop" || p.display === "AbsoluteLeftBottom") {
          // VVII: コンソール表示領域の左上 / 左下を原点に置く (行が画面内にある間だけ表示)。
          const y = p.ypos ?? 0;
          div.style.position = "fixed";
          div.style.left = `calc(var(--em-client-left, 0px) + ${p.xpos ?? 0}px)`;
          div.style.top = p.display === "AbsoluteLeftTop"
            ? `calc(var(--em-client-top, 0px) + ${y}px)`
            : `calc(var(--em-client-bottom, 100vh) + ${y}px)`;
          bEl.appendChild(div);
          ctx.trackClientDiv?.(row, div);
        } else if (p.display === "Absolute") {
          if (positioned && button.point_x) {
            div.style.left = `${(p.xpos ?? 0) - button.point_x}px`;
          }
          bEl.appendChild(div);
        } else {
          // 幅 0 のアンカーを現在位置に置き、div はそこを原点に絶対配置する。
          const anchor = doc.createElement("span");
          anchor.className = "em-div-anchor";
          anchor.style.position = "relative";
          anchor.style.display = "inline-block";
          anchor.style.width = "0";
          anchor.style.height = "0";
          anchor.style.verticalAlign = "top";
          anchor.appendChild(div);
          bEl.appendChild(anchor);
        }
      }
    }
    if (button.is_button) {
      bEl.addEventListener("mouseenter", () => {
        bEl.querySelectorAll?.("img").forEach((im) => (im.dataset.hovering = "1"));
        hoverSetters.forEach((f) => f(true));
        ctx.onButtonHover?.(button, true);
      });
      bEl.addEventListener("mouseleave", () => {
        bEl.querySelectorAll?.("img").forEach((im) => (im.dataset.hovering = "0"));
        hoverSetters.forEach((f) => f(false));
        ctx.onButtonHover?.(button, false);
      });
      // Emuera presses a button on mouse *down*. A "click" needs down and up on the same
      // element, which never happens when a short TINPUT loop redraws the screen in between.
      bEl.addEventListener("mousedown", (e) => ctx.onButtonClick?.(button, e));
    }
    if (button.title) {
      if (!button.is_button) bEl.dataset.hasTooltip = "1";
      bEl.addEventListener("mouseenter", (e) => ctx.onTooltip?.(button.title, e, true));
      bEl.addEventListener("mouseleave", (e) => ctx.onTooltip?.(button.title, e, false));
    }
    row.appendChild(bEl);
  }
  return row;
}

/**
 * Incremental line renderer (M10: `tickMs` is NOT part of `lastCtxKey`, preventing full DOM rebuilds).
 */
function refreshLineSprite(img, ctx, tick = img.dataset.spriteTick) {
  if (img.dataset.spriteHidden === "1") return;
  img.dataset.spriteTick = tick;
  const name = img.dataset.hovering === "1" && img.dataset.hoverSprite && img.dataset.hoverMissing !== "1"
    ? img.dataset.hoverSprite
    : img.dataset.sprite;
  img.src = spriteAssetUrl(ctx.assetBaseUrl, name, tick, ctx.assetVersion);
}

/** Rows per `.line-chunk` block (see createLineRenderer). */
export const LINE_CHUNK_ROWS = 256;

/** Keep row identity across updates while detaching distant chunks from layout. */
export function createLineRenderer(container, baseCtx) {
  let lastCtxKey = "";
  let lastLines = null;
  let rows = []; // every row element, oldest first
  let rowLines = []; // the DisplayLine each row was built from (parallel to `rows`)
  let chunks = []; // [{ el, n }] in order; together they hold `rows`

  const spritesIn = (row) => row.querySelectorAll?.("img[data-sprite]") ?? [];
  const observed = new WeakSet();
  const activeSprites = new Set();
  let spriteCtx = baseCtx;
  const Observer = container.ownerDocument?.defaultView?.IntersectionObserver;
  // Keep row boxes available for scrolling and log search. Limit sprite sources to
  // images near the viewport, including sprites positioned outside their own row.
  const spriteObserver = Observer ? new Observer((entries) => {
    for (const { target: img, isIntersecting } of entries) {
      if (!observed.has(img)) continue;
      if (isIntersecting) {
        activeSprites.add(img);
        delete img.dataset.spriteHidden;
        refreshLineSprite(img, spriteCtx, spriteCtx.tickMs);
      } else {
        activeSprites.delete(img);
        img.dataset.spriteHidden = "1";
        img.removeAttribute("src");
      }
    }
  }, { rootMargin: "128px 0px" }) : null;

  const releaseRow = (row) => {
    for (const img of spritesIn(row)) {
      observed.delete(img);
      activeSprites.delete(img);
      spriteObserver?.unobserve(img);
      img.dataset.spriteHidden = "1";
      delete img.dataset.hovering;
      img.removeAttribute?.("src");
    }
  };
  const doc = container.ownerDocument;
  const owners = new WeakMap();
  const chunkNodes = new WeakMap();
  let chunkObserver;
  let dragging = false;
  const observeRow = (row) => {
    if (!spriteObserver) return;
    for (const img of spritesIn(row)) {
      img.dataset.spriteHidden = "1";
      observed.add(img);
      spriteObserver.observe(img);
    }
  };
  const restore = (c) => {
    if (!c?.heights) return;
    const before = c.el.getBoundingClientRect();
    const top = viewport?.getBoundingClientRect().top;
    let anchorIndex = 0;
    let anchorTop = before.top;
    if (before.bottom <= top) {
      anchorIndex = c.n;
      anchorTop = before.bottom;
    } else if (before.top < top) {
      while (anchorIndex < c.n - 1 && anchorTop + c.heights[anchorIndex] <= top) {
        anchorTop += c.heights[anchorIndex++];
      }
    }
    c.el.style.height = "";
    c.el.className = "line-chunk";
    c.el.replaceChildren(...c.members);
    c.heights = null;
    for (const row of c.members) observeRow(row);
    if (viewport && before.top < top) {
      const after = anchorIndex === c.n ? c.el.getBoundingClientRect().bottom
        : c.members[anchorIndex].getBoundingClientRect().top;
      viewport.scrollTop += after - anchorTop;
    }
  };
  const selected = (c) => {
    const selection = doc.getSelection?.();
    if (selection?.containsNode(c.el, true)) return true;
    for (let i = 0; i < (selection?.rangeCount ?? 0); i++) {
      if (selection.getRangeAt(i).intersectsNode(c.el)) return true;
    }
    return false;
  };
  const hide = (c) => {
    if (c.heights || dragging || c === chunks.at(-1) || c === chunks.at(-2) || selected(c)
        || c.el.contains(doc.activeElement) || c.el.querySelector(".btn:hover, button:hover, .search-current")) return;
    const height = c.el.getBoundingClientRect().height;
    if (!height) return;
    c.heights = c.members.map(row => row.getBoundingClientRect().height);
    for (const row of c.members) releaseRow(row);
    c.el.style.height = height + "px";
    c.el.className = "line-chunk line-chunk-virtual";
    c.el.replaceChildren();
  };
  const restoreSelection = () => {
    for (const c of chunks) if (c.heights && selected(c)) restore(c);
  };
  doc?.addEventListener?.("selectionchange", restoreSelection);
  doc?.addEventListener?.("copy", restoreSelection, true);
  doc?.addEventListener?.("pointerdown", () => { dragging = true; });
  const endDrag = () => {
    if (dragging && chunks.length > 2) watchChunks();
    dragging = false;
  };
  doc?.addEventListener?.("pointerup", endDrag);
  doc?.addEventListener?.("pointercancel", endDrag);
  const viewport = container.closest?.("#console-viewport");
  const watchChunks = () => {
    chunkObserver?.disconnect();
    if (!Observer || chunks.length < 3) return;
    const height = viewport?.clientHeight || doc.defaultView.innerHeight || 1;
    chunkObserver = new Observer(entries => {
      for (const entry of entries) {
        const c = chunkNodes.get(entry.target);
        if (!c) continue;
        if (entry.isIntersecting) restore(c);
        else hide(c);
      }
    }, { root: viewport ?? null, rootMargin: (2 * height) + "px 0px" });
    for (const c of chunks) chunkObserver.observe(c.el);
  };
  const Resize = doc?.defaultView?.ResizeObserver;
  let layoutKey;
  const invalidate = () => {
    const view = doc.defaultView;
    const css = view.getComputedStyle(container);
    const key = [container.clientWidth, viewport?.clientHeight, view.devicePixelRatio, css.font, css.lineHeight].join("|");
    if (layoutKey === key) return;
    layoutKey = key;
    // Keep estimates until a chunk comes near the viewport and regains natural layout.
    watchChunks();
  };
  if (Resize) {
    const resize = new Resize(invalidate);
    resize.observe(container);
    if (viewport) resize.observe(viewport);
    doc.fonts?.addEventListener("loadingdone", watchChunks);
    doc.defaultView.addEventListener?.("resize", invalidate);
  }
  const revealRow = (indexOrElement) => {
    const row = typeof indexOrElement === "number" ? rows[indexOrElement] : indexOrElement;
    restore(owners.get(row));
    return row;
  };
  const discard = (c) => {
    chunkObserver?.unobserve(c.el);
    chunkNodes.delete(c.el);
    container.removeChild(c.el);
  };
  const trimChunk = (c, start, count) => {
    const removed = c.members.splice(start, count);
    if (c.heights) {
      c.heights.splice(start, count);
      c.el.style.height = c.heights.reduce((sum, height) => sum + height, 0) + "px";
    } else {
      for (const row of removed) c.el.removeChild(row);
    }
    c.n -= count;
  };
  const destroyRow = (row) => {
    releaseRow(row);
    spriteCtx.untrackClientDiv?.(row);
  };
  const reset = () => {
    for (const row of rows) destroyRow(row);
    chunkObserver?.disconnect();
    for (const c of chunks) chunkNodes.delete(c.el);
    container.replaceChildren();
    rows = [];
    rowLines = [];
    chunks = [];
  };
  const dropFront = (count) => {
    for (let i = 0; i < count; i++) destroyRow(rows[i]);
    let k = 0;
    let removedChunks = 0;
    while (k < count) {
      const c = chunks[removedChunks];
      if (c.n <= count - k) {
        discard(c);
        k += c.n;
        removedChunks++;
      } else {
        trimChunk(c, 0, count - k);
        k = count;
      }
    }
    chunks.splice(0, removedChunks);
    rows.splice(0, count);
    rowLines.splice(0, count);
  };
  const dropBack = (count) => {
    let k = rows.length;
    const stop = rows.length - count;
    for (let i = stop; i < rows.length; i++) destroyRow(rows[i]);
    while (k > stop && chunks.length) {
      const c = chunks[chunks.length - 1];
      if (c.n <= k - stop) { discard(c); k -= c.n; chunks.pop(); continue; }
      trimChunk(c, c.n - (k - stop), k - stop);
      k = stop;
    }
    rows.length = stop;
    rowLines.length = stop;
  };
  const push = (el, doc, line) => {
    let c = chunks[chunks.length - 1];
    if (!c || c.n >= LINE_CHUNK_ROWS) {
      c = { el: doc.createElement("div"), n: 0, members: [] };
      c.el.className = "line-chunk";
      container.appendChild(c.el);
      chunks.push(c);
      chunkNodes.set(c.el, c);
      if (chunks.length === 3) watchChunks();
      else chunkObserver?.observe(c.el);
      if (chunkObserver && chunks.length > 3) {
        const older = chunks.at(-3).el;
        chunkObserver.unobserve(older);
        chunkObserver.observe(older);
      }
    }
    c.el.appendChild(el);
    observeRow(el);
    owners.set(el, c);
    c.members.push(el);
    c.n++;
    rows.push(el);
    rowLines.push(line);
  };

  return {
    /** Row elements, oldest first (read-only). */
    rows: () => rows,
    revealRow,
    rowCount: () => rows.length,
    rowText: index => rowLines[index] ? linePlainText(rowLines[index]) : "",
    render(lines, ctxPatch = {}) {
      const ctx = { ...baseCtx, ...ctxPatch, deferLineSprites: Boolean(spriteObserver) };
      spriteCtx = ctx;
      const key = [
        ctx.assetBaseUrl,
        ctx.assetVersion,
        ctx.lineHeight,
        ctx.fontSize,
        ctx.focusColor,
        String(ctx.textDrawingMode ?? "TEXTRENDERER").toUpperCase(),
      ].join("|");
      if (key !== lastCtxKey) {
        lastCtxKey = key;
        lastLines = null;
        reset();
      }
      if (lines === lastLines) return rows.length;
      lastLines = lines;
      // Diff on the DisplayLine objects (pointer compares) and build elements only for new lines.
      // 履歴上限 (maxLog) で先頭行が捨てられた場合: 先頭側の消えた行だけを外す。
      // これが無いと先頭不一致で全行を外して付け直すことになり、上限到達後は毎回 O(全行) の DOM 操作になる。
      if (lines.length > 0 && rowLines.length > 0 && rowLines[0] !== lines[0]) {
        const start = rowLines.indexOf(lines[0]);
        dropFront(start < 0 ? rowLines.length : start);
      }
      let i = 0;
      while (i < rowLines.length && i < lines.length && rowLines[i] === lines[i]) i++;
      if (rowLines.length > i) dropBack(rowLines.length - i);
      for (const c of chunks.slice(-2)) restore(c);
      const doc = ctx.doc ?? container.ownerDocument;
      for (let j = i; j < lines.length; j++) {
        const l = lines[j];
        push(buildLineElement(l, ctx), doc, l);
      }
      return lines.length;
    },
    updateTicks(ctxPatch = {}) {
      const ctx = { ...baseCtx, ...ctxPatch };
      spriteCtx = ctx;
      if (spriteObserver) {
        for (const img of activeSprites) refreshLineSprite(img, ctx, ctx.tickMs);
        return;
      }
      const refresh = (root) => {
        for (const img of spritesIn(root)) refreshLineSprite(img, ctx, ctx.tickMs);
      };
      // 表示領域に掛かっている行の画像だけを更新する (Emuera もアニメで再描画するのは表示中の画面だけ)。
      // 履歴全体を更新すると、アニメタイマーのたびに履歴中の全画像を取り直すことになり、
      // 画像要求がセッションの処理待ち行列を埋めて入力への応答が遅れる。
      const view = ctx.viewportRect?.();
      if (!view) { for (const row of rows) refresh(row); return; }
      for (let k = rows.length - 1; k >= 0; k--) {
        const r = revealRow(k).getBoundingClientRect();
        if (r.bottom < view.top) break;
        if (r.top <= view.bottom) refresh(rows[k]);
      }
    },
  };
}

/** Render CBG layers into two containers (background/foreground), choosing hover image from `cbgHit`. */
export function renderCbg(doc, bgEl, fgEl, cbg, ctx) {
  const { background, foreground } = splitCbgLayers(cbg);
  const fill = (el, layers) => {
    el.replaceChildren();
    for (const layer of layers) {
      const urls = cbgLayerUrls(layer, ctx.assetBaseUrl, ctx.tickMs, ctx.assetVersion);
      if (!urls.normal) continue;
      const g = cbgLayerGeometry(layer, ctx.clientHeight);
      const hovered = layer.is_button && ctx.cbgHit != null && ctx.cbgHit >= 0 && layer.button_value === ctx.cbgHit && urls.hover;
      const img = doc.createElement("img");
      img.className = "cbg-layer";
      img.draggable = false;
      img.src = hovered ? urls.hover : urls.normal;
      if (hovered && urls.hover) {
        img.addEventListener("error", () => { img.src = urls.normal; }, { once: true });
      }
      img.style.left = `${g.left}px`;
      img.style.bottom = `${g.bottom}px`;
      if (g.width) img.style.width = `${g.width}px`;
      if (g.height) img.style.height = `${g.height}px`;
      el.appendChild(img);
    }
  };
  fill(bgEl, background);
  fill(fgEl, foreground);
}

/** Return a new array of bg image layers sorted by depth descending (larger depth drawn first). Stable for equal depths. */
export function bgImageLayers(layers) {
  const arr = Array.isArray(layers) ? layers.slice() : [];
  // Stable sort: use index as tiebreaker
  const indexed = arr.map((layer, idx) => ({ layer, idx }));
  indexed.sort((a, b) => {
    const da = a.layer.depth ?? 0;
    const db = b.layer.depth ?? 0;
    if (db !== da) return db - da; // descending by depth
    return a.idx - b.idx; // stable: preserve original order for equal depths
  });
  return indexed.map((item) => item.layer);
}

/** Render background images into a container. */
export function renderBgImages(doc, container, layers, ctx) {
  container.replaceChildren();
  const sorted = bgImageLayers(layers);
  for (const layer of sorted) {
    const img = doc.createElement("img");
    img.className = "bg-image";
    img.src = spriteAssetUrl(ctx.assetBaseUrl, layer.sprite_name, ctx.tickMs ?? 0, ctx.assetVersion ?? 0);
    img.alt = "";
    const opacity = Math.max(0, Math.min(1, layer.opacity ?? 1));
    Object.assign(img.style, {
      position: "absolute",
      inset: "0",
      width: "100%",
      height: "100%",
      objectFit: "contain",
      pointerEvents: "none",
      opacity: String(opacity),
    });
    container.appendChild(img);
  }
}

/** Render HTML island lines into a container. */
export function renderHtmlIsland(doc, container, lines, ctx) {
  container.replaceChildren();
  const arr = Array.isArray(lines) ? lines : [];
  for (const line of arr) {
    const el = buildLineElement(line, ctx);
    container.appendChild(el);
  }
  container.hidden = arr.length === 0;
}
