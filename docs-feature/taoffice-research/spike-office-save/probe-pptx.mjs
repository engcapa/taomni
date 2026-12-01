#!/usr/bin/env node
/**
 * PPTX 保存保持性探针：验证 §4.2-3 的「未改部件字节一致」与单次编辑的部件影响面。
 *
 * 依赖：@betteroffice/pptx@0.6.1（仓库不引入，装在仓库外）
 *   $env:PPTX_ROOT = "$env:TEMP\bo-hash-spike\node_modules\@betteroffice\pptx"
 *   node docs-feature/taoffice-research/spike-office-save/probe-pptx.mjs <file.pptx>
 *
 * 说明：PPTX 引擎的 save() 是同步调用，需要先 initWasm 传入 wasm 字节。
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { createHash } from "node:crypto";
import { readZipParts, diffParts } from "./zip-parts.mjs";

const source = process.argv[2];
if (!source) {
  console.error("usage: node probe-pptx.mjs <file.pptx>");
  process.exit(2);
}

const fail = (e) => {
  console.error("PROBE FAILED:", String((e && e.message) || e).slice(0, 400));
  process.exit(1);
};

async function loadPackage() {
  const root = process.env.PPTX_ROOT;
  if (root) {
    const entry = pathToFileURL(join(root, "dist", "index.js")).href;
    return { mod: await import(entry), wasm: join(root, "dist", "generated", "pptx_wasm_bg.wasm") };
  }
  const resolved = await import("@betteroffice/pptx");
  const pkg = join(process.cwd(), "node_modules", "@betteroffice", "pptx");
  return { mod: resolved, wasm: join(pkg, "dist", "generated", "pptx_wasm_bg.wasm") };
}

const report = (label, before, after) => {
  const { tally, dirTally, orderSame, files } = diffParts(readZipParts(before), readZipParts(after));
  return {
    label,
    fileParts: tally,
    dirEntries: dirTally,
    orderSame,
    changed: files
      .filter((r) => r.status !== "identical")
      .map((r) => ({ part: r.name, status: r.status, before: r.before, after: r.after })),
  };
};

async function main() {
  const { mod, wasm } = await loadPackage();
  await mod.initWasm(readFileSync(wasm));

  const bytes = readFileSync(source);
  const handle = mod.openPresentation(new Uint8Array(bytes), {});
  const out = { source, parts: readZipParts(bytes).parts.size, bytes: bytes.length, tests: [] };

  // 引擎自报的部件来源摘要，和实际部件摘要对照，确认两者一致
  const structured = handle.exportStructured({});
  const sourceParts = readZipParts(bytes).parts;
  out.provenance = (structured.content?.slides ?? []).map((slide) => {
    const part = slide.provenance?.part;
    const reported = slide.provenance?.partSha256;
    const actual = part ? sourceParts.get(part)?.sha256 : undefined;
    return { slide: slide.id, part, reportedSha256: reported ?? null, matchesSource: Boolean(actual && actual === reported) };
  });

  const noop = Buffer.from(handle.save());
  out.tests.push(report("A save()（打开后立即保存，无编辑）", bytes, noop));

  const second = Buffer.from(handle.save());
  out.tests.push(report("B 连续两次保存（幂等性）", noop, second));

  // 单次文本编辑：只应改动所属 slide 部件
  let match = null;
  try {
    match = handle.searchText("Slide")[0] ?? null;
  } catch (e) {
    out.edit = { skipped: `searchText 不可用：${String((e && e.message) || e).slice(0, 120)}` };
  }
  if (match) {
    const receipt = handle.insertText(match.storyId, match.start, "改");
    const edited = Buffer.from(handle.save());
    out.edit = {
      target: { storyId: match.storyId, start: match.start, end: match.end, text: match.text },
      receipt,
      diff: report("C save()（一次文本插入后）", noop, edited),
    };
    out.editSha = createHash("sha256").update(edited).digest("hex").slice(0, 16);
  }

  console.log(JSON.stringify(out, null, 2));
}

process.on("uncaughtException", fail);
process.on("unhandledRejection", fail);

await main();
