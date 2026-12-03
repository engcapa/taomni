const INVALID_SHEET_NAME = /[\\/?*\[\]:]/u;
const STRUCTURE_PARTS = new Set([
  "[Content_Types].xml",
  "_rels/.rels",
  "docProps/app.xml",
  "xl/workbook.xml",
  "xl/_rels/workbook.xml.rels",
  "xl/sharedStrings.xml",
  "xl/calcChain.xml",
]);

export function validateSheetName(raw, existingNames, ignoreIndex = -1) {
  const name = typeof raw === "string" ? raw.trim() : "";
  if (!name) throw new Error("Enter a worksheet name.");
  if (name.length > 31) throw new Error("Worksheet names cannot exceed 31 characters.");
  if (INVALID_SHEET_NAME.test(name) || name.startsWith("'") || name.endsWith("'")) {
    throw new Error("Worksheet names cannot contain \\ / ? * [ ] : or start/end with an apostrophe.");
  }
  const lower = name.toLocaleLowerCase();
  if (existingNames.some((entry, index) => index !== ignoreIndex && entry.toLocaleLowerCase() === lower)) {
    throw new Error("A worksheet with that name already exists.");
  }
  return name;
}

export function nextWorksheetName(existingNames) {
  const taken = new Set(existingNames.map((entry) => entry.toLocaleLowerCase()));
  let index = 1;
  while (taken.has(`sheet${index}`)) index++;
  return `Sheet${index}`;
}

export function isAllowedStructurePart(part) {
  return STRUCTURE_PARTS.has(part)
    || /^xl\/worksheets\/sheet\d+\.xml$/u.test(part)
    || /^xl\/worksheets\/_rels\/sheet\d+\.xml\.rels$/u.test(part)
    || /^xl\/printerSettings\/printerSettings\d+\.bin$/u.test(part);
}

export function verifyStructureParts(baseParts, candidateParts, samePart, samePackageMetadata) {
  const names = new Set([...Object.keys(baseParts), ...Object.keys(candidateParts)]);
  for (const part of names) {
    if (baseParts[part] && candidateParts[part] && samePart(baseParts[part], candidateParts[part])) continue;
    if (samePackageMetadata(part, baseParts[part], candidateParts[part])) continue;
    if (isAllowedStructurePart(part)) continue;
    throw new Error("The workbook could not preserve package part " + part + ".");
  }
}

export function buildSheetMutationOp({ action, index, to, name, sheets, allNames, resolveIndex }) {
  if (action === "add") {
    const targetName = name ? validateSheetName(name, allNames) : nextWorksheetName(allNames);
    const insertAt = index == null ? allNames.length
      : index < sheets.length ? resolveIndex(index) : allNames.length;
    return [{ type: "addSheet", name: targetName, index: insertAt }];
  }
  if (action === "rename") {
    const actual = resolveIndex(index);
    return [{ type: "renameSheet", sheet: actual, name: validateSheetName(name, allNames, actual) }];
  }
  if (action === "remove") {
    if (sheets.length <= 1) throw new Error("At least one visible worksheet is required.");
    if (!sheets[index]?.editable) throw new Error("This worksheet is read only.");
    return [{ type: "removeSheet", index: resolveIndex(index) }];
  }
  if (action === "move") {
    if (to < 0 || to >= sheets.length || index === to) return null;
    return [{ type: "moveSheet", from: resolveIndex(index), to: resolveIndex(to) }];
  }
  throw new Error("Unknown worksheet action.");
}

export function applyStagingStructure({ currentBytes, ops, openWorkbook, packageParts, samePart, samePackageMetadata }) {
  const baseParts = packageParts(currentBytes);
  const staging = openWorkbook(currentBytes);
  let bytes;
  try {
    const res = staging.applyOps(ops);
    if (!res.applied) throw new Error("This change cannot be applied at the selected position.");
    const saved = staging.saveWithWarnings();
    if (saved.warnings.length) throw new Error("Excel package changes need review before saving.");
    bytes = new Uint8Array(saved.bytes);
  } finally {
    staging.dispose();
  }
  verifyStructureParts(baseParts, packageParts(bytes), samePart, samePackageMetadata);
  return bytes;
}
