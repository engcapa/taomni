import { measurementDecimal, measurementName } from "./acpTurnTable";

// Inspect the exact tokens, including duplicate names and decimal spelling.
// JSON.parse would collapse duplicates and normalize the reviewed values.
export function columnLayout(text: string): { fields: number; rows: number } | undefined {
  if (text.length > 4096 || /[^\x20-\x7e\r\n\t]|\r(?!\n)/.test(text)) return;
  const field = /[ \t\r\n]*"([A-Za-z0-9]+)"[ \t\r\n]*:[ \t\r\n]*\[/y;
  const item = /[ \t\r\n]*(true|false|[-.0-9]+)[ \t\r\n]*([,\]])/y;
  const next = /[ \t\r\n]*([,}])/y;
  const names = new Set<string>();
  const start = /^[ \t\r\n]*\{/.exec(text);
  if (!start) return;
  let offset = start[0].length;
  let rows = 0;
  for (;;) {
    field.lastIndex = offset;
    const name = field.exec(text)?.[1];
    if (!name || !measurementName.test(name) || names.has(name) || names.size === 16) return;
    names.add(name);
    item.lastIndex = field.lastIndex;
    let count = 0;
    let flags: boolean | undefined;
    for (;;) {
      const cell = item.exec(text);
      if (!cell || ++count > 128) return;
      const flag = cell[1] === "true" || cell[1] === "false";
      if ((!flag && !measurementDecimal.test(cell[1])) || (flags !== undefined && flag !== flags)) return;
      flags = flag;
      if (cell[2] === "]") break;
    }
    if (rows && count !== rows) return;
    rows = count;
    next.lastIndex = item.lastIndex;
    const separator = next.exec(text);
    if (!separator) return;
    offset = next.lastIndex;
    if (separator[1] === "}") break;
  }
  if (names.size < 2 || text.slice(offset).trim()) return;
  return { fields: names.size, rows };
}

export function validTurnColumns(text: string) {
  return columnLayout(text) !== undefined;
}
