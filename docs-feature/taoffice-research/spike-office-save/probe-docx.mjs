#!/usr/bin/env node
/**
 * DOCX 保存保持性探针：验证 §4.2-3 的「未改部件字节一致」。
 *
 * 依赖：@betteroffice/docx@0.6.1（仓库不引入，装在仓库外）
 *   $tmp = Join-Path $env:TEMP 'bo-hash-spike'; mkdir $tmp; cd $tmp
 *   npm init -y; npm i @betteroffice/docx@0.6.1
 *   $env:BO_DOCX_ROOT = "$tmp\node_modules\@betteroffice\docx"
 *   node docs-feature/taoffice-research/spike-office-save/probe-docx.mjs <file.docx>
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { readZipParts, diffParts, firstDiffXml } from "./zip-parts.mjs";

const source = process.argv[2];
if (!source) {
  console.error("usage: node probe-docx.mjs <file.docx>");
  process.exit(2);
}

const fail = (e) => {
  console.error("PROBE FAILED:", String((e && e.message) || e).slice(0, 400));
  process.exit(1);
};

async function loadPackage() {
  const root = process.env.BO_DOCX_ROOT;
  if (!root) {
    return { core: await import("@betteroffice/docx"), yrs: await import("@betteroffice/docx/yrs") };
  }
  return {
    core: await import(pathToFileURL(join(root, "dist", "core.mjs")).href),
    yrs: await import(pathToFileURL(join(root, "dist", "yrs", "index.mjs")).href),
  };
}

const report = (label, before, after, extra = {}) => {
  const { tally, dirTally, orderSame, files } = diffParts(readZipParts(before), readZipParts(after));
  return {
    label,
    fileParts: tally,
    dirEntries: dirTally,
    orderSame,
    changed: files
      .filter((r) => r.status !== "identical")
      .map((r) => ({ part: r.name, status: r.status, before: r.before, after: r.after })),
    ...extra,
  };
};

async function main() {
  const { core, yrs } = await loadPackage();
  const bytes = readFileSync(source);
  const out = { source, parts: readZipParts(bytes).parts.size, bytes: bytes.length, tests: [] };

  // A) 整包重存（兼容回退路径）
  {
    const doc = await core.parseDocx(bytes);
    out.tests.push(report("A repackDocx 整包重存（无操作）", bytes, Buffer.from(await core.repackDocx(doc))));
  }

  // B) 文档级选择性保存
  {
    const doc = await core.parseDocx(bytes);
    const originalBuffer = doc.originalBuffer.slice(0);
    for (const [label, opts] of [
      ["B1 attemptSelectiveSave（无改动）", { changedParaIds: new Set(), structuralChange: false, hasUntrackedChanges: false }],
      ["B2 attemptSelectiveSave（有未跟踪改动）", { changedParaIds: new Set(), structuralChange: false, hasUntrackedChanges: true }],
      ["B3 attemptSelectiveSave（结构变化）", { changedParaIds: new Set(), structuralChange: true, hasUntrackedChanges: false }],
    ]) {
      const selected = await core.attemptSelectiveSave(doc, originalBuffer, opts);
      out.tests.push(
        selected
          ? report(label, bytes, Buffer.from(selected))
          : { label, refused: true, note: "返回 null：调用方必须回退整包重存" },
      );
    }
  }

  // C/D) 会话保存（设计采用的主路径）
  const session = await yrs.createYrsSession({ clientId: 4242 });
  try {
    await session.openDocx(new Uint8Array(bytes));
    const first = await yrs.saveYrsDocx(session);
    const firstBytes = Buffer.from(first.bytes);
    out.tests.push(report("C saveYrsDocx（打开后立即保存）", bytes, firstBytes, { keptUnchanged: first.keptUnchanged ?? null }));

    const second = await yrs.saveYrsDocx(session);
    const secondBytes = Buffer.from(second.bytes);
    out.tests.push(report("D1 连续两次保存（幂等性）", firstBytes, secondBytes, { keptUnchanged: second.keptUnchanged ?? null }));
    out.tests.push(report("D2 原始文件 vs 第二次保存", bytes, secondBytes));

    const original = readZipParts(bytes);
    const after = readZipParts(secondBytes);
    out.firstDiff = ["word/document.xml", "word/header1.xml", "docProps/core.xml"]
      .map((part) => firstDiffXml(original, after, part))
      .filter(Boolean);
  } finally {
    session.destroy();
  }

  console.log(JSON.stringify(out, null, 2));
}

process.on("uncaughtException", fail);
process.on("unhandledRejection", fail);

await main();
