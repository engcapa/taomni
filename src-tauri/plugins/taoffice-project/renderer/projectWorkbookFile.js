import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { strFromU8, strToU8, unzipSync, zipSync } from "fflate";

const XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';
const MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACKAGE_REL = "http://schemas.openxmlformats.org/package/2006/relationships";
const CT = "application/vnd.openxmlformats-officedocument.spreadsheetml";
const WORKBOOK = "xl/workbook.xml";
const WORKBOOK_RELS = "xl/_rels/workbook.xml.rels";
const MAX_READ_BYTES = 48 * 1024 * 1024;
export const MAX_WORKBOOK_BYTES = MAX_OFFICE_BYTES;
export const STYLE = { header: 1, input: 2, dateInput: 3, date: 4, day: 5, hours: 6 };

export function columnName(index) {
  let name = "";
  for (let value = index + 1; value > 0; value = Math.floor((value - 1) / 26)) {
    name = String.fromCharCode(65 + (value - 1) % 26) + name;
  }
  return name;
}

function escape(value) {
  return String(value).replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll('"', "&quot;");
}

export const styled = (value, style) => ({ value, style });
export const formula = (expression, value, style) => ({ expression, value, style });
export const headings = (values) => values.map((value) => styled(value, STYLE.header));

function writeCell(cell, row, column) {
  if (cell === undefined || cell === null) return "";
  const { value, style, expression, shared } = typeof cell === "object" ? cell : { value: cell };
  const start = `<c r="${columnName(column)}${row}"${style ? ` s="${style}"` : ""}`;
  if (expression || shared) {
    const type = typeof value === "string" ? ' t="str"' : "";
    const cache = value === undefined ? "" : `<v>${escape(value)}</v>`;
    const attributes = shared ? ` t="shared" si="${shared.id}"${shared.range ? ` ref="${shared.range}"` : ""}` : "";
    const encoded = expression ? `<f${attributes}>${escape(expression)}</f>` : `<f${attributes}/>`;
    return `${start}${type}>${encoded}${cache}</c>`;
  }
  if (typeof value === "string") {
    // Excel treats literal _xNNNN_ sequences as escaped characters.
    const literal = value.replace(/_x[0-9a-f]{4}_/giu, (part) => "_x005F_" + part.slice(1));
    return `${start} t="inlineStr"><is><t xml:space="preserve">${escape(literal)}</t></is></c>`;
  }
  return Number.isFinite(value) ? `${start}><v>${value}</v></c>` : `${start}/>`;
}

const font = (color, weight = "") => `<font>${weight}<sz val="11"/><color rgb="${color}"/><name val="Calibri"/></font>`;
const fill = (color) => `<fill><patternFill patternType="solid"><fgColor rgb="${color}"/><bgColor indexed="64"/></patternFill></fill>`;
const conditionalFill = (color) => `<dxf><fill><patternFill><bgColor rgb="${color}"/></patternFill></fill></dxf>`;
function styles() {
  const format = (fontId, fillId, numFmtId) => `<xf numFmtId="${numFmtId}" fontId="${fontId}" fillId="${fillId}" borderId="0" xfId="0" applyFont="1" applyFill="1" applyNumberFormat="1"/>`;
  return `<styleSheet xmlns="${MAIN}"><numFmts count="3">
    <numFmt numFmtId="164" formatCode="yyyy-mm-dd hh:mm"/>
    <numFmt numFmtId="165" formatCode="mm-dd"/>
    <numFmt numFmtId="166" formatCode="0.##"/>
    </numFmts><fonts count="3">${font("FF18283D")}${font("FFFFFFFF", "<b/>")}${font("FF1154A1")}</fonts>
    <fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>
    ${fill("FF253C53")}${fill("FFEAF3FF")}</fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
    <cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
    <cellXfs count="7">${[format(0, 0, 0), format(1, 2, 0), format(2, 3, 0), format(2, 3, 164),
      format(0, 0, 164), format(0, 0, 165), format(2, 3, 166)].join("")}</cellXfs>
    <cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
    <dxfs count="2">${conditionalFill("FF188786")}${conditionalFill("FF2F5B91")}</dxfs></styleSheet>`;
}

function sheetXml({ rows, widths, freeze, conditional, landscape }) {
  const [rowSplit = 0, colSplit = 0] = freeze ?? [];
  const activePane = rowSplit && colSplit ? "bottomRight" : rowSplit ? "bottomLeft" : "topRight";
  const pane = freeze
    ? `<pane ySplit="${rowSplit}" xSplit="${colSplit}" topLeftCell="${columnName(colSplit)}${rowSplit + 1}" activePane="${activePane}" state="frozen"/>`
    : "";
  const columns = widths?.map((width, index) => `<col min="${index + 1}" max="${index + 1}" width="${width}" customWidth="1"/>`).join("");
  const data = rows.map((cells, index) => `<row r="${index + 1}">${cells.map((cell, column) => writeCell(cell, index + 1, column)).join("")}</row>`).join("");
  const rules = conditional?.map(({ range, test, style }, index) => `<conditionalFormatting sqref="${range}"><cfRule type="expression" dxfId="${style}" priority="${index + 1}"><formula>${escape(test)}</formula></cfRule></conditionalFormatting>`).join("");
  return `<worksheet xmlns="${MAIN}">${landscape ? '<sheetPr><pageSetUpPr fitToPage="1"/></sheetPr>' : ""}
    <sheetViews><sheetView workbookViewId="0" showGridLines="0">${pane}</sheetView></sheetViews>
    ${columns ? `<cols>${columns}</cols>` : ""}<sheetData>${data}</sheetData>${rules ?? ""}
    ${landscape ? '<pageMargins left="0.25" right="0.25" top="0.35" bottom="0.35" header="0" footer="0"/><pageSetup paperSize="9" orientation="landscape" fitToWidth="1" fitToHeight="0"/>' : ""}
    </worksheet>`;
}

export function writeWorkbook(sheets) {
  const worksheet = (index) => `worksheets/sheet${index + 1}.xml`;
  const types = sheets.map((_, index) => `<Override PartName="/xl/${worksheet(index)}" ContentType="${CT}.worksheet+xml"/>`).join("");
  const relationships = (items) => `<Relationships xmlns="${PACKAGE_REL}">${items.map(([type, target], index) =>
    `<Relationship Id="rId${index + 1}" Type="${REL}/${type}" Target="${target}"/>`).join("")}</Relationships>`;
  const xml = (value) => strToU8(XML + value);
  const files = {
    "[Content_Types].xml": xml(`<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
      <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
      <Default Extension="xml" ContentType="application/xml"/>
      <Override PartName="/${WORKBOOK}" ContentType="${CT}.sheet.main+xml"/>
      <Override PartName="/xl/styles.xml" ContentType="${CT}.styles+xml"/>${types}</Types>`),
    "_rels/.rels": xml(relationships([["officeDocument", WORKBOOK]])),
    [WORKBOOK_RELS]: xml(relationships([...sheets.map((_, index) => ["worksheet", worksheet(index)]), ["styles", "styles.xml"]])),
    [WORKBOOK]: xml(`<workbook xmlns="${MAIN}" xmlns:r="${REL}"><bookViews><workbookView activeTab="0"/></bookViews><sheets>
      ${sheets.map(({ name, hidden }, index) => `<sheet name="${escape(name)}" sheetId="${index + 1}"${hidden ? ' state="hidden"' : ""} r:id="rId${index + 1}"/>`).join("")}
      </sheets><calcPr calcId="191029" calcMode="auto" fullCalcOnLoad="1"/></workbook>`),
    "xl/styles.xml": xml(styles()),
  };
  sheets.forEach((sheet, index) => { files[`xl/${worksheet(index)}`] = xml(sheetXml(sheet)); });
  const bytes = zipSync(files, { level: 4, mtime: new Date(1980, 0, 1) });
  if (bytes.length > MAX_WORKBOOK_BYTES) throw new Error("The exported workbook exceeds 512 MiB.");
  return bytes;
}

function readXml(bytes, namespace) {
  if (!bytes) throw new Error("A required Project workbook part is missing.");
  const xml = strFromU8(bytes);
  if (/<!(?:DOCTYPE|ENTITY)/iu.test(xml)) throw new Error("The workbook XML cannot declare a document type.");
  const root = new DOMParser().parseFromString(xml, "application/xml").documentElement;
  if (root.namespaceURI !== namespace || root.querySelector("parsererror")) throw new Error("The workbook contains invalid XML.");
  return root;
}

function partPath(target) {
  const path = target?.startsWith("/") ? target.slice(1) : `xl/${target}`;
  if (!/^xl\/(?:[A-Za-z0-9_]+\/)*[A-Za-z0-9_.-]+\.xml$/u.test(path) || path.includes("..")) {
    throw new Error("The workbook contains an invalid part path.");
  }
  return path;
}

function readParts(bytes, names) {
  let total = 0;
  const seen = new Set();
  return unzipSync(bytes, { filter({ name, originalSize }) {
    if (!names.has(name)) return false;
    total += originalSize;
    if (seen.has(name) || total > MAX_READ_BYTES) throw new Error("The workbook has duplicate or oversized data parts.");
    seen.add(name);
    return true;
  } });
}

const elements = (node, name) => [...node.getElementsByTagNameNS(MAIN, name)];
const stringText = (node) => elements(node, "t").filter((item) => item.parentElement?.localName !== "rPh")
  .map((item) => item.textContent).join("").replace(/_x([0-9a-f]{4})_/giu, (_, hex) => String.fromCharCode(parseInt(hex, 16)));

function readSheet(root, strings, columns, maxRows) {
  const rows = new Map();
  for (const node of elements(root, "row")) {
    const row = Number(node.getAttribute("r"));
    if (!Number.isInteger(row) || row < 1 || row > maxRows || rows.has(row)) {
      throw new Error("The workbook contains unexpected rows.");
    }
    const cells = new Map();
    for (const cell of elements(node, "c")) {
      const address = /^([A-Z]+)(\d+)$/u.exec(cell.getAttribute("r") ?? "");
      if (!address || Number(address[2]) !== row || !columns.includes(address[1])) continue;
      if (cells.has(address[1])) throw new Error("The workbook contains duplicate cells.");
      const type = cell.getAttribute("t");
      const value = elements(cell, "v")[0]?.textContent;
      if (type === "s" && (!/^\d+$/u.test(value ?? "") || strings?.[Number(value)] === undefined)) {
        throw new Error("The workbook contains an invalid shared string.");
      }
      const data = type === "inlineStr" ? stringText(cell) : type === "s" ? strings[Number(value)]
        : !type || type === "n" ? (value ? Number(value) : undefined) : value;
      cells.set(address[1], { value: data, type, formula: elements(cell, "f").length > 0 });
    }
    rows.set(row, cells);
  }
  return rows;
}

export function readWorkbookSheets(bytes, requested) {
  if (!bytes.length || bytes.length > MAX_WORKBOOK_BYTES) throw new Error("Project workbooks are limited to 512 MiB.");
  const index = readParts(bytes, new Set([WORKBOOK, WORKBOOK_RELS]));
  const workbook = readXml(index[WORKBOOK], MAIN);
  const relationships = readXml(index[WORKBOOK_RELS], PACKAGE_REL);
  const targets = new Map([...relationships.children].filter((node) => node.getAttribute("TargetMode") !== "External")
    .map((node) => [node.getAttribute("Id"), node]));
  const shared = [...targets.values()].find((node) => node.getAttribute("Type") === `${REL}/sharedStrings`);
  const stringsPath = shared && partPath(shared.getAttribute("Target"));
  const sheets = new Map();
  for (const sheet of elements(workbook, "sheet")) {
    const name = sheet.getAttribute("name");
    if (!Object.hasOwn(requested, name)) continue;
    const target = targets.get(sheet.getAttributeNS(REL, "id"));
    if (sheets.has(name) || target?.getAttribute("Type") !== `${REL}/worksheet`) {
      throw new Error("The workbook has an invalid Project worksheet.");
    }
    sheets.set(name, partPath(target.getAttribute("Target")));
  }
  if (sheets.size !== Object.keys(requested).length) throw new Error("Choose an XLSX workbook exported from TaOffice Project.");
  const paths = new Set(sheets.values());
  if (stringsPath) paths.add(stringsPath);
  const parts = readParts(bytes, paths);
  const strings = stringsPath && elements(readXml(parts[stringsPath], MAIN), "si").map(stringText);
  return {
    date1904: ["1", "true"].includes(elements(workbook, "workbookPr")[0]?.getAttribute("date1904")),
    sheets: Object.fromEntries([...sheets].map(([name, path]) => [name,
      readSheet(readXml(parts[path], MAIN), strings, ...requested[name])])),
  };
}
