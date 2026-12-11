import { strFromU8, strToU8, unzipSync, zipSync } from "fflate";

const TRANSFER_BYTES = 768 * 1024;
const MAX_BYTES = 512 * 1024 * 1024;

// Convert a legacy workbook (xls/xlsb/ods) or a macro-enabled workbook (xlsm)
// into plain XLSX bytes so the file opens in GridCraft through the same path
// as a native .xlsx workbook. Legacy formats are converted by the signed
// plugin host (calamine); macro workbooks are stripped of their VBA parts
// here (the resulting copy-only save semantics are unchanged).
export async function convertLegacyWorkbook(bytes, format, signal, api) {
  const kind = format?.toLowerCase();
  if (kind === "xlsm") return convertMacroWorkbook(bytes);
  if (!api?.invoke) throw new Error("engine");
  if (!bytes?.length || bytes.length > MAX_BYTES) throw new Error("limits");
  const id = crypto.randomUUID();
  const copyId = crypto.randomUUID();
  const options = { signal };
  try {
    await api.invoke("workbook/begin", { id, size: bytes.length, format: kind }, options);
    for (let offset = 0; offset < bytes.length; offset += TRANSFER_BYTES) {
      signal.throwIfAborted();
      const block = bytes.subarray(offset, offset + TRANSFER_BYTES);
      const chunks = [];
      for (let index = 0; index < block.length; index += 8192) {
        chunks.push(String.fromCharCode(...block.subarray(index, index + 8192)));
      }
      await api.invoke("workbook/append", { id, offset, data: btoa(chunks.join("")) }, options);
    }
    const { size } = await api.invoke("workbook/convert", { id, copyId }, options);
    if (!Number.isSafeInteger(size) || size <= 0 || size > MAX_BYTES) {
      throw new Error("limits");
    }
    const converted = new Uint8Array(size);
    for (let offset = 0; offset < size; offset += TRANSFER_BYTES) {
      const { data } = await api.invoke("workbook/copyChunk", { id, copyId, offset }, options);
      const block = atob(data);
      if (block.length !== Math.min(TRANSFER_BYTES, size - offset)) {
        throw new Error("engine");
      }
      for (let index = 0; index < block.length; index++) converted[offset + index] = block.charCodeAt(index);
    }
    return converted;
  } finally {
    if (api.deferCleanup) api.deferCleanup("workbook/releaseCopy", { id, copyId });
    else void api.invoke("workbook/releaseCopy", { id, copyId }).catch(() => {});
    void api.invoke("workbook/close", { id }).catch(() => {});
  }
}

export function convertMacroWorkbook(bytes) {
  if (!bytes?.length || bytes.length > MAX_BYTES) throw new Error("limits");
  let parts;
  try {
    parts = unzipSync(bytes);
  } catch {
    throw new Error("format");
  }
  for (const name of Object.keys(parts)) {
    if (/^xl\/vbaproject/i.test(name)) delete parts[name];
  }
  const typesName = "[Content_Types].xml";
  if (!parts[typesName]) throw new Error("format");
  let types = strFromU8(parts[typesName]);
  types = types
    .replaceAll("macroEnabled.main+xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml")
    .replace(/<Override[^>]*PartName="\/xl\/vbaProject[^"]*"[^>]*\/>/gi, "");
  parts[typesName] = strToU8(types);
  const relsName = "xl/_rels/workbook.xml.rels";
  if (parts[relsName]) {
    const rels = strFromU8(parts[relsName]).replace(
      /<Relationship[^>]*Target="[^"]*vbaProject[^"]*"[^>]*\/>/gi,
      "",
    );
    parts[relsName] = strToU8(rels);
  }
  return zipSync(parts, { level: 6 });
}
