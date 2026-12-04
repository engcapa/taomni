import { workbookRangeAddress } from "./workbookTables.js";

const horizontal = Object.freeze({ Left: "left", Center: "center", Right: "right", CenterContinuous: "centerContinuous" });
const vertical = new Map([["Top", "top"], ["Center", "middle"], ["Bottom", "bottom"],
  ["Justify", "justify"], ["Distributed", "distributed"]]);
export const workbookStyleFields = [
  "fontFamily", "fontSize", "bold", "italic", "underline", "strikethrough",
  "textColor", "fillColor", "horizontalAlignment", "verticalAlignment", "textWrapping",
];
const booleanFields = new Set(["bold", "italic", "underline", "strikethrough"]);
const hexColor = /^#[0-9a-f]{6}$/i;
const fontName = /^[^\u0000-\u001f\u007f]{1,120}$/u;
const borderPresets = new Set(["all", "outer", "bottom", "none"]);

export const defaultWorkbookBorderLine = Object.freeze({ style: "solid", color: null });

export function workbookStylePatch(field, value) {
  if (field === "border") {
    const input = typeof value === "string" ? { preset: value } : value;
    const { preset, style = defaultWorkbookBorderLine.style, color = defaultWorkbookBorderLine.color } = input ?? {};
    if (!borderPresets.has(preset)) throw new Error("Choose a supported border preset.");
    if (typeof style !== "string" || !Object.hasOwn(workbookBorderLineStrokes, style)) {
      throw new Error("Choose a supported border line style.");
    }
    if (color !== null && (typeof color !== "string" || !hexColor.test(color))) {
      throw new Error("Choose a valid six-digit color.");
    }
    const border = { preset, style };
    if (preset !== "none" && color !== null) border.color = color.toLowerCase();
    return { border };
  }
  if (field === "horizontalAlignment") {
    if (!Object.values(horizontal).includes(value)) throw new Error("Choose a supported horizontal alignment.");
    return { horizontalAlignment: value };
  }
  if (field === "verticalAlignment") {
    if (!["top", "middle", "bottom"].includes(value)) throw new Error("Choose a supported vertical alignment.");
    return { verticalAlignment: value };
  }
  if (booleanFields.has(field)) {
    if (typeof value !== "boolean") throw new Error("Choose a valid text formatting toggle.");
    return { [field]: value };
  }
  if (field === "fontFamily") {
    if (typeof value !== "string" || !fontName.test(value) || !value.trim()) throw new Error("Choose a supported font name.");
    return { fontFamily: value.trim() };
  }
  if (field === "fontSize") {
    if (!Number.isFinite(value) || value < 6 || value > 72) throw new Error("Choose a font size between 6 and 72 pt.");
    return { fontSize: value };
  }
  if (field === "textWrapping") {
    if (!["wrap", "overflow", "clip"].includes(value)) throw new Error("Choose a supported text wrapping mode.");
    return { textWrapping: value };
  }
  if (field !== "textColor" && field !== "fillColor") throw new Error("Choose a supported cell style.");
  if (value === null) return { clear: [field] };
  if (typeof value !== "string" || !hexColor.test(value)) throw new Error("Choose a valid six-digit color.");
  return { [field]: value };
}

function verticalValue(alignment) {
  return vertical.get(alignment.v) ?? "bottom";
}

export function workbookAppearanceTargets(handle, sheet, start, end, field, value) {
  const { formats, columns, sourceStyles } = handle.captureFormat(sheet, workbookRangeAddress(start, end));
  const targets = new Map();
  formats.forEach(({ font, alignment }, offset) => {
    const matches = field === "underline" ? (value ? font.underline && !font.underline_style : !font.underline)
      : field === "horizontalAlignment" ? horizontal[alignment.h] === value : verticalValue(alignment) === value;
    if (matches) return;
    const row = start.row + Math.floor(offset / columns);
    const column = start.column + offset % columns;
    if (!targets.has(row)) targets.set(row, []);
    targets.get(row).push({ column, style: sourceStyles?.[offset] });
  });
  return targets;
}

function projectedColor(value) {
  return hexColor.test(value) ? value.toLowerCase() : undefined;
}

const borderStrokes = {
  Thin: "1px solid", Hair: "1px solid", Medium: "2px solid", Thick: "3px solid", Double: "3px double",
  Dotted: "1px dotted", Dashed: "1px dashed", MediumDashed: "2px dashed", DashDot: "1px dashed",
  MediumDashDot: "2px dashed", DashDotDot: "1px dashed", MediumDashDotDot: "2px dashed", SlantDashDot: "2px dashed",
};

export const workbookBorderLineStrokes = Object.freeze({
  solid: borderStrokes.Thin,
  dashed: borderStrokes.Dashed,
  dotted: borderStrokes.Dotted,
  double: borderStrokes.Double,
});

export function workbookBorderStyles(borders, previousColumn, previousRow) {
  if (!borders) return undefined;
  const visible = {
    top: previousRow?.bottom ? null : borders.top,
    right: borders.right,
    bottom: borders.bottom,
    left: previousColumn?.right ? null : borders.left,
  };
  return Object.fromEntries(Object.entries(visible).flatMap(([side, edge]) => {
    if (!edge) return [];
    const line = borderStrokes[edge.style] ?? borderStrokes.Thin;
    const color = projectedColor(edge.color?.Rgb) ?? "var(--taomni-text)";
    return [[`--taoffice-excel-border-${side}`, `${line} ${color}`]];
  }));
}

export function projectWorkbookStyles(handle, index, start, end, normalFont) {
  const { formats, columns } = handle.captureFormat(index, workbookRangeAddress(start, end));
  const resolved = new Map();
  return formats.map(({ alignment, font, fill, border }, offset) => {
    const point = { row: start.row + Math.floor(offset / columns), column: start.column + offset % columns };
    const text = font.color;
    const solid = fill?.Solid;
    const explicitText = text && text !== "Auto" && (text.Theme?.idx !== 1 || text.Theme.tint !== 0);
    const usesColor = explicitText || solid;
    let colorFields;
    if (usesColor) {
      const key = JSON.stringify([text, solid]);
      if (!resolved.has(key)) {
        const formatting = handle.selectionFormatting(index, workbookRangeAddress(point, point));
        resolved.set(key, {
          textColor: explicitText ? projectedColor(formatting.textColor) : undefined,
          fillColor: solid ? projectedColor(formatting.fillColor) : undefined,
          paper: projectedColor(formatting.fillColor),
          ink: projectedColor(formatting.textColor),
        });
      }
      colorFields = resolved.get(key);
    }
    const style = {};
    const align = horizontal[alignment.h];
    if (align) style.horizontalAlignment = align;
    if (font.name && font.name !== normalFont?.name) style.fontFamily = font.name;
    if (Number.isFinite(font.size_pt) && font.size_pt !== normalFont?.size_pt) style.fontSize = font.size_pt;
    if (font.bold) style.bold = true;
    if (font.italic) style.italic = true;
    if (font.underline) {
      style.underline = true;
      if (font.underline_style) style.underlineStyle = font.underline_style;
    }
    if (font.strike) style.strikethrough = true;
    if (alignment.v) style.verticalAlignment = verticalValue(alignment);
    if (alignment.wrap_text) style.textWrapping = "wrap";
    if (Object.values(border ?? {}).some(Boolean)) style.borders = border;
    if (colorFields) Object.assign(style, colorFields);
    return Object.keys(style).length ? style : undefined;
  });
}

export function workbookSelectionStyle(cells, { start, end }, defaultStyle) {
  const area = cells.filter(({ row, column }) => row >= start.row && row <= end.row
    && column >= start.column && column <= end.column);
  return Object.fromEntries(workbookStyleFields.map((field) => {
    const fallback = defaultStyle?.[field] ?? (field === "verticalAlignment" ? "bottom" : null);
    const values = new Set(area.map((cell) => cell.style?.[field] ?? fallback));
    return [field, { value: values.size === 1 ? values.values().next().value : null, mixed: values.size > 1 }];
  }));
}
