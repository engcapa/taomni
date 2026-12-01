import { workbookRangeAddress } from "./workbookTables.js";

const horizontal = Object.freeze({ Left: "left", Center: "center", Right: "right" });
export const workbookStyleFields = ["horizontalAlignment", "textColor", "fillColor"];
const hexColor = /^#[0-9a-f]{6}$/i;

export function workbookStylePatch(field, value) {
  if (field === "horizontalAlignment") {
    if (!Object.values(horizontal).includes(value)) throw new Error("Choose a supported horizontal alignment.");
    return { horizontalAlignment: value };
  }
  if (field !== "textColor" && field !== "fillColor") throw new Error("Choose a supported cell style.");
  if (value === null) return { clear: [field] };
  if (typeof value !== "string" || !hexColor.test(value)) throw new Error("Choose a valid six-digit color.");
  return { [field]: value };
}

function projectedColor(value) {
  return hexColor.test(value) ? value.toLowerCase() : undefined;
}

export function projectWorkbookStyles(handle, index, start, end) {
  const { formats, columns } = handle.captureFormat(index, workbookRangeAddress(start, end));
  const resolved = new Map();
  return formats.map(({ alignment, font, fill }, offset) => {
    const point = { row: start.row + Math.floor(offset / columns), column: start.column + offset % columns };
    const text = font.color;
    const solid = fill?.Solid;
    const explicitText = text && text !== "Auto" && (text.Theme?.idx !== 1 || text.Theme.tint !== 0);
    const usesColor = explicitText || solid;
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
      return { horizontalAlignment: horizontal[alignment.h], ...resolved.get(key) };
    }
    const horizontalAlignment = horizontal[alignment.h];
    return horizontalAlignment ? { horizontalAlignment } : undefined;
  });
}

export function workbookSelectionStyle(cells, { start, end }) {
  const area = cells.filter(({ row, column }) => row >= start.row && row <= end.row
    && column >= start.column && column <= end.column);
  return Object.fromEntries(workbookStyleFields.map((field) => {
    const values = new Set(area.map((cell) => cell.style?.[field] ?? null));
    return [field, { value: values.size === 1 ? values.values().next().value : null, mixed: values.size > 1 }];
  }));
}
