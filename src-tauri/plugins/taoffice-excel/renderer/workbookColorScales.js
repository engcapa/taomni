import { SaxesParser } from "saxes";
import { a1Rectangle } from "./workbookSortReferences.js";
import { attribute, spreadsheet } from "./workbookPackageParts.js";

function scaleStop(tag) {
  const type = attribute(tag, "type");
  if (type === "min" || type === "max") return { type };
  if (!["num", "percent", "percentile"].includes(type)) return null;
  const text = attribute(tag, "val");
  const value = Number(text);
  return text && Number.isFinite(value) ? { type, value } : null;
}

function rgbColor(tag) {
  const match = /^(?:[a-f\d]{2})?([a-f\d]{6})$/iu.exec(attribute(tag, "rgb") ?? "");
  return match ? match[1].match(/../g).map((channel) => parseInt(channel, 16)) : null;
}

export function worksheetPresentation(bytes) {
  const scales = [];
  let gridlines = true;
  let area, rule, insideScale = false;
  const parser = new SaxesParser({ xmlns: true });
  parser.on("opentag", (tag) => {
    if (tag.uri !== spreadsheet) return;
    switch (tag.local) {
      case "sheetView":
        if ((attribute(tag, "workbookViewId") ?? "0") === "0") {
          gridlines = !["0", "false"].includes(attribute(tag, "showGridLines"));
        }
        break;
      case "conditionalFormatting": area = a1Rectangle(attribute(tag, "sqref")); break;
      case "cfRule":
        rule = area && attribute(tag, "type") === "colorScale"
          ? { ...area, priority: Number(attribute(tag, "priority")), stops: [], colors: [] } : null;
        break;
      case "colorScale": insideScale = true; break;
      case "cfvo": if (insideScale && rule) rule.stops.push(scaleStop(tag)); break;
      case "color": if (insideScale && rule) rule.colors.push(rgbColor(tag)); break;
    }
  });
  parser.on("closetag", (tag) => {
    if (tag.uri !== spreadsheet) return;
    if (tag.local === "colorScale") insideScale = false;
    if (tag.local === "conditionalFormatting") area = null;
    if (tag.local !== "cfRule") return;
    if (rule && [2, 3].includes(rule.stops.length) && rule.colors.length === rule.stops.length
      && rule.stops.every(Boolean) && rule.colors.every(Boolean)) scales.push(rule);
    rule = null;
  });
  parser.write(new TextDecoder().decode(bytes)).close();
  return { gridlines, scales: scales.sort((a, b) => b.priority - a.priority) };
}

function bound({ type, value }, sorted) {
  const low = sorted[0], high = sorted.at(-1);
  if (type === "min") return low;
  if (type === "max") return high;
  if (type === "num") return value;
  const fraction = Math.max(0, Math.min(100, value)) / 100;
  if (type === "percent") return low + (high - low) * fraction;
  const index = (sorted.length - 1) * fraction;
  return sorted[Math.floor(index)] + (sorted[Math.ceil(index)] - sorted[Math.floor(index)]) * (index % 1);
}

function colorAt(value, limits, colors) {
  const end = limits.findIndex((stop) => stop >= value);
  if (end <= 0) return end === 0 ? colors[0] : colors.at(-1);
  const fraction = (value - limits[end - 1]) / (limits[end] - limits[end - 1]);
  return colors[end - 1].map((channel, i) => Math.round(channel + fraction * (colors[end][i] - channel)));
}

export function applyColorScales(scales, cells, start, end, revision, readRange) {
  for (const rule of scales) {
    if (rule.end.row < start.row || rule.end.column < start.column
      || rule.start.row > end.row || rule.start.column > end.column) continue;
    const members = cells.filter(({ row, column, typedValue }) => typedValue?.kind === "number"
      && row >= rule.start.row && row <= rule.end.row && column >= rule.start.column && column <= rule.end.column);
    if (!members.length) continue;
    if (rule.revision !== revision) {
      const contained = rule.start.row >= start.row && rule.start.column >= start.column
        && rule.end.row <= end.row && rule.end.column <= end.column;
      const numbers = contained ? members.map(({ typedValue }) => typedValue.value) : readRange(rule);
      if (!numbers?.length) continue;
      numbers.sort((a, b) => a - b);
      rule.limits = rule.stops.map((stop) => bound(stop, numbers));
      rule.revision = revision;
    }
    const limits = rule.limits;
    for (const cell of members) {
      const color = colorAt(cell.typedValue.value, limits, rule.colors);
      cell.style = { ...cell.style, paper: "rgb(" + color.join(", ") + ")", ink: cell.style?.ink ?? "#000000" };
    }
  }
}
