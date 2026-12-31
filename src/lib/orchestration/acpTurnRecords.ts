import { measurementDecimal, measurementName } from "./acpTurnTable";

// Keep the byte spelling and reject duplicate keys. JSON.parse would overwrite
// a repeated field and coerce the reviewed decimal to a floating point number.
export function validTurnRecords(text: string): boolean {
  if (text.length > 4096 || /[^\x20-\x7e\r\n\t]|\r(?!\n)/.test(text)) return false;
  const spacing = /[ \t\r\n]*/y;
  const field = /"([A-Za-z0-9]+)"/y;
  const cell = /true|false|[-.0-9]+/y;
  let offset = 0;
  function skip() {
    spacing.lastIndex = offset;
    spacing.exec(text);
    offset = spacing.lastIndex;
  }
  function consume(symbol: string) {
    skip();
    if (text[offset] !== symbol) return false;
    offset++;
    return true;
  }
  function token(expression: RegExp) {
    skip();
    expression.lastIndex = offset;
    const match = expression.exec(text);
    if (!match) return undefined;
    offset = expression.lastIndex;
    return match[1] ?? match[0];
  }

  if (!consume("[")) return false;
  let shape: Map<string, boolean> | undefined;
  let count = 0;
  do {
    if (++count > 128 || !consume("{")) return false;
    const row = new Map<string, boolean>();
    do {
      const name = token(field);
      if (!name || !measurementName.test(name) || row.has(name) || row.size === 16 || !consume(":")) return false;
      const raw = token(cell);
      if (!raw) return false;
      const flag = raw === "true" || raw === "false";
      if ((!flag && !measurementDecimal.test(raw)) || (shape && shape.get(name) !== flag)) return false;
      row.set(name, flag);
    } while (consume(","));
    if (!consume("}") || row.size < 2 || (shape && shape.size !== row.size)) return false;
    shape = row;
  } while (consume(","));
  if (!consume("]")) return false;
  skip();
  return offset === text.length;
}
