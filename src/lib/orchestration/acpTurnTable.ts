// Each picker fixes the delimiter. No detection or table format conversion.
// Review the original bytes. Never parse into numbers and reserialize them.
export const measurementName = /^(?:x|y|z|sample|count|value|min|max|mean|total|ratio|ok|valid|c(?:[1-9]|1[0-6]))$/;
export const measurementDecimal = /^-?(?:0|[1-9][0-9]{0,8})(?:\.[0-9]{1,6})?$/;

export function validTurnTable(text: string) {
  return measurements(text, ",");
}

export function validTurnQuotedTable(text: string) {
  return measurements(text, ",", true);
}

export function validTurnTsv(text: string) {
  return measurements(text, "\t");
}

function measurements(text: string, delimiter: "," | "\t", quoted = false) {
  if (text.length > 4096 || /[^\x20-\x7e\r\n\t]/.test(text) || (delimiter === "," && text.includes("\t"))
    || /\r(?!\n)/.test(text) || (text.includes("\r") && /(?:^|[^\r])\n/.test(text))) return false;
  const rows = text.split(/\r?\n/);
  if (rows[rows.length - 1] === "") rows.pop();
  if (rows.length < 2 || rows.length > 129) return false;
  // Empty cells are never valid. Reject partial wrapping, and let the
  // existing token grammar reject any embedded quotes or escapes.
  function token(raw: string) {
    if (!quoted) return raw;
    return raw.startsWith('"') && raw.endsWith('"') ? raw.slice(1, -1) : "";
  }
  const names = rows[0].split(delimiter).map(token);
  if (names.length < 2 || names.length > 16 || new Set(names).size !== names.length
    || !names.every((name) => measurementName.test(name))) return false;
  const booleans: boolean[] = [];
  for (let i = 1; i < rows.length; i++) {
    const cells = rows[i].split(delimiter);
    if (cells.length !== names.length) return false;
    for (let j = 0; j < cells.length; j++) {
      const cell = token(cells[j]);
      const flag = cell === "true" || cell === "false";
      if ((!flag && !measurementDecimal.test(cell)) || (i > 1 && flag !== booleans[j])) return false;
      if (i === 1) booleans.push(flag);
    }
  }
  return true;
}
