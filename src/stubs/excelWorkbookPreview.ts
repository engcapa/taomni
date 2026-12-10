import { strToU8, zipSync } from "fflate";
import { MAX_OFFICE_BYTES } from "../../src-tauri/crates/taomni-plugin-api/frontend/taofficeLimits";
const FIXTURE_KEY = "taomni.preview.taoffice-excel.workbook.v1";

interface Cell { row: number; column: number; value: string; formula?: string }
interface Sheet { rows: number; columns: number; cells: Cell[] }
type LegacyFormat = "xls" | "xlsb" | "ods";
interface Fixture { hash: string; format?: LegacyFormat; sheets: Record<string, Sheet> }
interface Transfer { bytes: Uint8Array; offset: number; format?: LegacyFormat }

const transfers = new Map<string, Transfer>();
const copies = new Map<string, Uint8Array>();

const MAIN_NS = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

function escapeXml(text: string): string {
  return text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}

/** Translate ODS bracketed references such as [.B2] or [$Sheet1.$B$2] to A1 notation. */
function normalizeFormula(raw: string): string {
  const stripped = raw.replace(/^(?:of:|oooc:)/, "").replace(/^=/, "");
  return stripped.replace(/\[([^\]]*)\]/g, (_match, body: string) =>
    body.split(":").map((part) => {
      const segments = part.split(".").filter((segment) => segment.length > 0);
      if (segments.length === 1) return segments[0];
      if (segments.length === 2) {
        const sheet = segments[0].replace(/^\$/, "").replace(/^'|'$/g, "");
        const quoted = /^[A-Za-z0-9_.]+$/.test(sheet) ? sheet : `'${sheet.replaceAll("'", "''")}'`;
        return `${quoted}!${segments[1]}`;
      }
      return part;
    }).join(":"));
}

function columnLetters(column: number): string {
  let letters = "";
  for (let n = column + 1; n > 0; n = Math.floor((n - 1) / 26)) {
    letters = String.fromCharCode(65 + ((n - 1) % 26)) + letters;
  }
  return letters;
}

/** Synthesize a minimal XLSX package from the fixture cell model (browser-preview conversion). */
function synthesizeXlsx(sheets: Record<string, Sheet>): Uint8Array {
  const shared: string[] = [];
  const sharedIds = new Map<string, number>();
  let refs = 0;
  const sharedId = (text: string): number => {
    refs++;
    const existing = sharedIds.get(text);
    if (existing !== undefined) return existing;
    const id = shared.length;
    shared.push(text);
    sharedIds.set(text, id);
    return id;
  };
  const sheetXml = (sheet: Sheet): string => {
    const byRow = new Map<number, Cell[]>();
    for (const cell of sheet.cells) {
      if (cell.formula || cell.value !== "") {
        const row = byRow.get(cell.row) ?? [];
        row.push(cell);
        byRow.set(cell.row, row);
      }
    }
    let maxRow = 0;
    let maxColumn = 0;
    let rows = "";
    for (const [row, cells] of [...byRow.entries()].sort((a, b) => a[0] - b[0])) {
      maxRow = Math.max(maxRow, row);
      let cellsXml = "";
      for (const cell of cells.sort((a, b) => a.column - b.column)) {
        maxColumn = Math.max(maxColumn, cell.column);
        const ref = `${columnLetters(cell.column)}${cell.row + 1}`;
        const numeric = /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/i.test(cell.value);
        if (cell.formula) {
          const formula = normalizeFormula(cell.formula);
          cellsXml += numeric
            ? `<c r="${ref}"><f>${escapeXml(formula)}</f><v>${cell.value}</v></c>`
            : `<c r="${ref}" t="str"><f>${escapeXml(formula)}</f><v>${escapeXml(cell.value)}</v></c>`;
        } else if (numeric) {
          cellsXml += `<c r="${ref}"><v>${cell.value}</v></c>`;
        } else {
          cellsXml += `<c r="${ref}" t="s"><v>${sharedId(cell.value)}</v></c>`;
        }
      }
      rows += `<row r="${row + 1}">${cellsXml}</row>`;
    }
    const dimension = `A1:${columnLetters(maxColumn)}${maxRow + 1}`;
    return `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="${MAIN_NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><dimension ref="${dimension}"/><sheetData>${rows}</sheetData></worksheet>`;
  };
  const names = Object.keys(sheets);
  const sheetParts = names.map((name) => sheetXml(sheets[name]));
  const overrides = [
    `<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>`,
    ...names.map((_, i) => `<Override PartName="/xl/worksheets/sheet${i + 1}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>`),
    `<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>`,
  ].join("");
  const parts: Record<string, Uint8Array> = {
    "[Content_Types].xml": strToU8(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>${overrides}</Types>`),
    "_rels/.rels": strToU8(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>`),
    "xl/workbook.xml": strToU8(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="${MAIN_NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets>${names.map((name, i) => `<sheet name="${escapeXml(name).replaceAll('"', "&quot;")}" sheetId="${i + 1}" r:id="rId${i + 1}"/>`).join("")}</sheets></workbook>`),
    "xl/styles.xml": strToU8(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="${MAIN_NS}"><fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border/></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs></styleSheet>`),
  };
  const rels = [
    ...names.map((_, i) => `<Relationship Id="rId${i + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet${i + 1}.xml"/>`),
    `<Relationship Id="rId${names.length + 1}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>`,
    `<Relationship Id="rId${names.length + 2}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>`,
  ].join("");
  parts["xl/_rels/workbook.xml.rels"] = strToU8(`<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${rels}</Relationships>`);
  names.forEach((_, i) => {
    parts[`xl/worksheets/sheet${i + 1}.xml`] = strToU8(sheetParts[i]);
  });
  const sst = `<?xml version="1.0" encoding="UTF-8" standalone="yes"?><sst xmlns="${MAIN_NS}" count="${refs}" uniqueCount="${shared.length}">${shared.map((text) => `<si><t xml:space="preserve">${escapeXml(text)}</t></si>`).join("")}</sst>`;
  parts["xl/sharedStrings.xml"] = strToU8(sst);
  return zipSync(parts, { level: 6 });
}

async function loadFixtureSheets(transfer: Transfer): Promise<Record<string, Sheet>> {
  const stored = JSON.parse(localStorage.getItem(FIXTURE_KEY) ?? "null") as Fixture | Fixture[] | null;
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", new Uint8Array(transfer.bytes)));
  const hash = Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join("");
  const fixture = [stored].flat().find((entry) => entry?.hash === hash && entry.format === transfer.format);
  if (!fixture || transfer.offset !== transfer.bytes.length) {
    throw new Error("The browser fixture could not open this workbook");
  }
  return fixture.sheets;
}

/** Serve the browser fixture conversion only after the renderer transfers the actual fixture bytes. */
export async function invokeExcelPreview(command: string, payload: unknown) {
  const { id, size, offset, data, format, copyId } = payload as {
    id: string; size: number; offset: number; data: string;
    format?: LegacyFormat; copyId?: string;
  };
  if (command === "workbook/close") {
    transfers.delete(id);
    return null;
  }
  if (command === "workbook/releaseCopy") {
    if (copyId) copies.delete(`${id}:${copyId}`);
    return null;
  }
  if (command === "workbook/copyChunk") {
    const bytes = copyId ? copies.get(`${id}:${copyId}`) : undefined;
    if (!bytes || !Number.isSafeInteger(offset) || offset < 0 || offset >= bytes.length) {
      throw new Error("The workbook copy is unavailable");
    }
    const block = bytes.subarray(offset, Math.min(offset + 768 * 1024, bytes.length));
    let binary = "";
    for (let index = 0; index < block.length; index += 8192) {
      binary += String.fromCharCode(...block.subarray(index, index + 8192));
    }
    return { data: btoa(binary) };
  }
  if (command === "workbook/begin") {
    if (!Number.isSafeInteger(size) || size <= 0 || size > MAX_OFFICE_BYTES) throw new Error("Invalid workbook size");
    transfers.set(id, { bytes: new Uint8Array(size), offset: 0, format });
    return null;
  }
  const transfer = transfers.get(id);
  if (!transfer) throw new Error("Excel conversion session expired");
  switch (command) {
    case "workbook/append": {
      const bytes = Uint8Array.from(atob(data), (char) => char.charCodeAt(0));
      if (offset !== transfer.offset || offset + bytes.length > transfer.bytes.length) throw new Error("Invalid workbook block");
      transfer.bytes.set(bytes, offset);
      transfer.offset += bytes.length;
      return null;
    }
    case "workbook/convert": {
      if (!copyId) throw new Error("Workbook conversion requires a copy id");
      const sheets = await loadFixtureSheets(transfer);
      const bytes = synthesizeXlsx(sheets);
      copies.set(`${id}:${copyId}`, bytes);
      return { size: bytes.length };
    }
    default: throw new Error("Workbook command is unavailable");
  }
}
