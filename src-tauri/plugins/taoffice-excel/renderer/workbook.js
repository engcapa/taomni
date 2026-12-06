import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
export const ROWS = 32;
export const COLUMNS = 12;
export const XLSX_ROWS = 1048576;
export const XLSX_COLUMNS = 16384;
const MAX_BYTES = MAX_OFFICE_BYTES;
const CHUNK_BYTES = 768 * 1024;
const PREVIEW_POLL_MS = 25;

export function legacyWorkbookFormat(extension) {
  const format = extension?.toLowerCase();
  return format === "xls" || format === "xlsb" || format === "ods" ? format : undefined;
}

async function waitForPreview(api, command, request, signal) {
  for (;;) {
    signal.throwIfAborted();
    const result = await api.invoke(command, request, { signal });
    signal.throwIfAborted();
    if (result?.pending !== true) return result;
    await new Promise((resolve) => setTimeout(resolve, PREVIEW_POLL_MS));
  }
}

export async function openWorkbook(api, source, id, signal) {
  const workbook = await source.read();
  signal.throwIfAborted();
  if (workbook.size > MAX_BYTES) throw new Error("Workbook preview is limited to 512 MiB.");
  const options = { signal };
  const format = legacyWorkbookFormat(source.extension);
  await api.invoke("workbook/begin", { id, size: workbook.size, ...(format ? { format } : {}) }, options);
  for (let offset = 0; offset < workbook.size; offset += CHUNK_BYTES) {
    const bytes = new Uint8Array(await workbook.slice(offset, offset + CHUNK_BYTES).arrayBuffer());
    signal.throwIfAborted();
    const chunks = [];
    for (let index = 0; index < bytes.length; index += 8192) {
      chunks.push(String.fromCharCode(...bytes.subarray(index, index + 8192)));
    }
    await api.invoke("workbook/append", { id, offset, data: btoa(chunks.join("")) }, options);
  }
  return format
    ? waitForPreview(api, "workbook/open", { id, background: true }, signal)
    : api.invoke("workbook/open", { id }, options);
}

export function readWorkbookWindow(api, request, signal) {
  return request.sequence === undefined
    ? api.invoke("workbook/sheet", request, { signal })
    : waitForPreview(api, "workbook/sheet", request, signal);
}

export function columnName(column) {
  let name = "";
  for (let index = column + 1; index > 0; index = Math.floor((index - 1) / 26)) {
    name = String.fromCharCode(65 + (index - 1) % 26) + name;
  }
  return name;
}

export function cellKey(row, column) {
  return `${row}/${column}`;
}

export function moveInSheet(event, current, dimensions) {
  const { row, column } = current;
  const { rows, columns, hiddenRows = [] } = dimensions;
  let nextRow = row;
  let nextColumn = column;
  switch (event.key) {
    case "Enter": nextRow += event.shiftKey ? -1 : 1; break;
    case "Tab": nextColumn += event.shiftKey ? -1 : 1; break;
    case "ArrowUp": nextRow--; break;
    case "ArrowDown": nextRow++; break;
    case "ArrowLeft": nextColumn--; break;
    case "ArrowRight": nextColumn++; break;
    case "PageUp": nextRow -= ROWS; break;
    case "PageDown": nextRow += ROWS; break;
    case "Home": nextColumn = 0; if (event.ctrlKey || event.metaKey) nextRow = 0; break;
    case "End":
      nextColumn = dimensions.usedEnd?.column ?? columns - 1;
      if (event.ctrlKey || event.metaKey) nextRow = dimensions.usedEnd?.row ?? rows - 1;
      break;
    default: return null;
  }
  const direction = Math.sign(nextRow - row);
  nextRow = Math.max(0, Math.min(rows - 1, nextRow));
  while (direction && hiddenRows.includes(nextRow)) nextRow += direction;
  return {
    row: nextRow >= 0 && nextRow < rows ? nextRow : row,
    column: Math.max(0, Math.min(columns - 1, nextColumn)),
  };
}

export function tsv(cells, start, end) {
  const firstRow = Math.min(start.row, end.row);
  const finalRow = Math.max(start.row, end.row);
  const firstColumn = Math.min(start.column, end.column);
  const finalColumn = Math.max(start.column, end.column);
  const rows = [];
  for (let row = firstRow; row <= finalRow; row++) {
    const values = [];
    for (let column = firstColumn; column <= finalColumn; column++) {
      const value = cells.get(cellKey(row, column))?.value ?? "";
      values.push(/[\t\r\n"]/.test(value) ? '"' + value.replaceAll('"', '""') + '"' : value);
    }
    rows.push(values.join("\t"));
  }
  return rows.join("\n");
}

export function decodeAddress(value) {
  const match = /^([A-Z]+)(\d+)$/.exec(value);
  if (!match) throw new Error("Invalid workbook range address.");
  return {
    row: Number(match[2]) - 1,
    column: Array.from(match[1]).reduce((index, char) => index * 26 + char.charCodeAt(0) - 64, 0) - 1,
  };
}
