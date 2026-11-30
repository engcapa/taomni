import { number } from "./visioDrawioGeometry.js";

export const PT = 4 / 3;
export const escapeXml = (value) => String(value)
  .replace(/[\u0000-\u0008\u000b\u000c\u000e-\u001f\uFFFE\uFFFF]/gu, "")
  .replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;")
  .replaceAll("\r", "&#13;").replaceAll("\n", "&#10;").replaceAll("\t", "&#9;");

const cssProperties = new Set(["fill", "fill-opacity", "stroke", "stroke-width", "stroke-opacity", "stroke-dasharray",
  "stroke-linecap", "stroke-linejoin", "filter", "mask", "clip-path", "marker-start", "marker-end",
  "stop-color", "stop-opacity", "opacity", "font-family", "font-weight", "font-style", "font-size",
  "text-anchor", "text-decoration", "visibility", "display"]);

export function presentation(element, inherited = {}) {
  const result = { ...inherited };
  for (const name of cssProperties) {
    if (element.hasAttribute(name)) result[name] = element.getAttribute(name);
  }
  for (const part of (element.getAttribute("style") ?? "").split(";")) {
    const split = part.indexOf(":");
    const name = part.slice(0, split).trim();
    if (split > 0 && cssProperties.has(name)) result[name] = part.slice(split + 1).trim();
  }
  return result;
}

const color = (value, fallback = "none") => /^#[\da-f]{3}(?:[\da-f]{3})?$/iu.test(value ?? "") ? value
  : ["black", "white", "none"].includes(value) ? value : fallback;
const reference = (value) => /^url\(#([\w:.-]+)\)$/iu.exec(value ?? "")?.[1];
const percent = (value) => Math.max(0, Math.min(100, number(Number(value) * 100)));

export function paint(props, definitions, remember) {
  const paint = Object.create(null);
  const gradient = definitions.get(reference(props.fill));
  paint.fillColor = color(props.fill, props.fill ? "none" : "#000000");
  paint.strokeColor = color(props.stroke);
  if (props.filter || props.mask || props["clip-path"]) remember("effects");
  if (gradient && ["linearGradient", "radialGradient"].includes(gradient.localName)) {
    const stops = [...gradient.children].filter((element) => element.localName === "stop").map(element => presentation(element));
    if (stops.length) {
      const first = stops[0];
      const last = stops.at(-1);
      const axis = (name) => parseFloat(gradient.getAttribute(name) ?? "0") || 0;
      const dx = axis("x2") - axis("x1");
      const dy = axis("y2") - axis("y1");
      paint.fillColor = color(first["stop-color"], "#000000");
      paint.gradientColor = color(last["stop-color"], paint.fillColor);
      paint.gradientDirection = Math.abs(dx) >= Math.abs(dy) ? dx < 0 ? "west" : "east" : dy < 0 ? "north" : "south";
      if (last["stop-opacity"] !== undefined) paint.gradientOpacity = percent(last["stop-opacity"]);
      if (gradient.localName === "radialGradient" || stops.length > 2 || gradient.hasAttribute("gradientTransform")) remember("gradient");
    }
  } else if (reference(props.fill)) {
    paint.fillColor = "#ffffff";
    remember("pattern");
  }
  if (props["stroke-width"] !== undefined) paint.strokeWidth = number(parseFloat(props["stroke-width"]) * PT);
  const dash = props["stroke-dasharray"]?.split(/[\s,]+/u).map(Number).filter((item) => Number.isFinite(item) && item > 0);
  if (dash?.length) {
    paint.dashed = 1;
    const width = Number(props["stroke-width"]) || 1;
    paint.dashPattern = dash.map((item) => number(item / width)).join(" ");
  }
  if (props["fill-opacity"] !== undefined) paint.fillOpacity = percent(props["fill-opacity"]);
  if (props["stroke-opacity"] !== undefined) paint.strokeOpacity = percent(props["stroke-opacity"]);
  if (props.opacity !== undefined) paint.opacity = percent(props.opacity);
  return paint;
}

export function markers(props, definitions) {
  const styles = {};
  for (const [edge, property] of [["start", "marker-start"], ["end", "marker-end"]]) {
    const marker = definitions.get(reference(props[property]));
    styles[`${edge}Arrow`] = "none";
    if (!marker) continue;
    const shape = marker.firstElementChild;
    const data = shape?.getAttribute("d") ?? shape?.getAttribute("points") ?? "";
    const isOpen = shape?.getAttribute("fill") === "none"
      || (shape?.localName === "polyline" && data.trim().split(/\s+/u).length === 3);
    styles[`${edge}Arrow`] = shape?.localName === "circle" || shape?.localName === "ellipse" ? "oval"
      : isOpen ? "open" : "classic";
    styles[`${edge}Fill`] = isOpen ? 0 : 1;
    const width = parseFloat(marker.getAttribute("markerWidth") || "6");
    styles[`${edge}Size`] = Math.max(1, Math.min(50, number(width * PT)));
  }
  return styles;
}

const safeFont = (font) => /^[-\p{L}\p{N} _,']{1,140}$/u.test(font ?? "") ? font.replaceAll("'", "") : "Arial";
function runStyle(props) {
  const size = Math.max(1, Math.min(1440, number(parseFloat(props["font-size"] || "12") * PT)));
  const font = safeFont(props["font-family"]);
  const weight = /^(?:bold|[6-9]00)$/u.test(props["font-weight"] ?? "") ? "bold" : "normal";
  const face = props["font-style"] === "italic" ? "italic" : "normal";
  const decoration = /^(?:underline|line-through)$/u.test(props["text-decoration"] ?? "") ? props["text-decoration"] : "none";
  return { size, font, weight, face, css: `font-size:${size}px;font-family:${font};color:${color(props.fill, "#000000")};font-weight:${weight};font-style:${face};text-decoration:${decoration}` };
}

function textRuns(node, props) {
  const style = runStyle(props);
  const runs = [];
  for (const child of node.childNodes) {
    if (child.nodeType === 3 && child.nodeValue !== "") {
      // LibreVenge writes a formatting newline after opening each tspan
      // and after closing it. Keep the breaks inside the actual text.
      const value = child.nodeValue.replace(/^\n/u, "").replace(/[\r\t]/gu, " ");
      if (!value) continue;
      value.split("\n").forEach((line, index) => {
        if (index) runs.push({ break: true });
        if (line) runs.push({ ...style, value: line });
      });
    } else if (child.nodeType === 1 && child.localName === "tspan") {
      if (child.hasAttribute("x") || Number(child.getAttribute("dy"))) runs.push({ break: true });
      runs.push(...textRuns(child, presentation(child, props)));
    }
  }
  return runs;
}

export function textLabel(element, props, measure) {
  const runs = textRuns(element, props);
  if (runs[0]?.break) runs.shift();
  if (runs.every((run) => run.break || !run.value.trim())) return null;
  const maxSize = Math.max(...runs.map(({ size }) => size ?? 0));
  const runWidths = [0];
  for (const run of runs) {
    if (run.break) runWidths.push(0);
    else {
      if (measure) measure.font = `${run.face} ${run.weight} ${run.size}px ${run.font}`;
      runWidths[runWidths.length - 1] += (measure?.measureText(run.value).width
        ?? Array.from(run.value).length * run.size * 0.65) / PT;
    }
  }
  const width = Math.max(2, ...runWidths);
  const height = maxSize * runWidths.length * 1.28 / PT;
  const align = ["middle", "end"].includes(props["text-anchor"]) ? props["text-anchor"] : "start";
  let x = parseFloat(element.getAttribute("x") ?? "0") - (align === "middle" ? width / 2 : align === "end" ? width : 0);
  let y = parseFloat(element.getAttribute("y") ?? "0") - maxSize * 0.9 / PT;
  const rotation = /rotate\(\s*([-\d.]+)(?:[ ,]+([-\d.]+)[ ,]+([-\d.]+))?/u.exec(element.getAttribute("transform") ?? "");
  if (rotation) {
    const radians = Number(rotation[1]) * Math.PI / 180;
    const cx = Number(rotation[2] ?? 0);
    const cy = Number(rotation[3] ?? 0);
    const dx = x + width / 2 - cx;
    const dy = y + height / 2 - cy;
    x = cx + dx * Math.cos(radians) - dy * Math.sin(radians) - width / 2;
    y = cy + dx * Math.sin(radians) + dy * Math.cos(radians) - height / 2;
  }
  const value = runs.map((run) => run.break ? "<br/>" : `<span style="${run.css}">${escapeXml(run.value)}</span>`).join("");
  return {
    kind: "text", box: { x, y, width, height }, value,
    style: { shape: "text", fillColor: "none", strokeColor: "none", align: align === "middle" ? "center" : align === "end" ? "right" : "left",
      verticalAlign: "top", html: 1, spacing: 0, fontSize: maxSize, ...(rotation ? { rotation: number(rotation[1]) } : {}) },
  };
}
