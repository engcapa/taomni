// Only for the independently approved public XLSX and DOCX paths.
// Retain the typed grid. A sequence of numeric cells is not one long number.
import { checkedCells, safeWorkbookSequence, type Cell } from "./localWorkbook";

const encoder = new TextEncoder();

function sequence(cells: Cell[]) {
  let previous = "";
  let compact = "";
  for (const { kind, value } of cells) {
    if (kind !== "text") continue;
    if (/[〈〉]/u.test(value)) throw new Error();
    const plain = value.normalize("NFKC").replace(/\s/gu, "");
    if (!plain) continue;
    if (!safeWorkbookSequence(previous + plain)) throw new Error();
    previous = plain;
    compact += plain.replace(/[^\p{L}\p{N}]/gu, "");
  }
  if (/pass(?:word|code|phrase|wd)|bearer|token|secret|credential|(?:private|access|api)key|authorization|密钥|密码|验证码|令牌|口令|\p{N}{8}/iu.test(compact)) {
    throw new Error();
  }
}

// Check already validated rectangles. Group by address before choosing a
// column so that both values are included even if one side is blank.
export function checkPublicText(cells: Cell[], width: number, after?: Cell[]) {
  const groups = cells.map((cell, i) => after ? [cell, after[i]] : [cell]);
  sequence(groups.flat());
  for (let col = 0; col < width; col++) {
    sequence(groups.filter((_, i) => i % width === col).flat());
  }
}

export function checkPublicGrid(list: Cell[], area: { addresses: string[]; width: number }) {
  let size = 0;
  for (const cell of checkedCells(list, area.addresses)) {
    size += encoder.encode(cell.value).length;
    if (size > 4096 || /[\\/:|%\x60\u3008\u3009\uff01-\uff5e]/.test(cell.value)) throw new Error();
  }
  checkPublicText(list, area.width);
}
