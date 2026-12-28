import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const maximumLines = 800;
const roots = ["mobile-web/src", "src", "src-tauri/src", "src-tauri/tests", "src-tauri/crates", "src-tauri/plugins", "scripts", "vite-plugins"];
const sourceExtension = /\.(?:[cm]?js|tsx?|rs|py|css)$/;
const ignoredDirectories = new Set(["node_modules", "target", "dist", ".git", ".gradle"]);
// This gitignored directory contains downloaded third-party sources and generated
// WASM build output, not Taomni implementation files.
const visioWasmBuildCache = path.join(root, "src-tauri/plugins/taoffice-visio/wasm/.build");

// These are declarative inputs, generated bindings, or documented rustfmt-expanded test suites pending extraction.
// Rationale and follow-up: docs-issue/refactor-p0-p5-implementation-20261021.md.
const exceptions = new Map([
  ["src-tauri/src/hbase/thrift/idl.rs", "Generated Thrift bindings; regenerate from the IDL."],
  ["src/lib/i18n/locales/en.ts", "English locale dictionary."],
  ["src/lib/i18n/locales/zh-CN.ts", "Chinese locale dictionary."],
  ["src-tauri/src/commands/mod.rs", "Homogeneous compile-time Tauri command routing table."],
  ["src-tauri/crates/taomni-plugin-api/frontend/drawio/vendor/viewer-static.min.js", "Unmodified draw.io distribution asset. See adjacent README for its pinned source."],
  ["src-tauri/src/browser/tests/session.rs", "Rust 2024 rustfmt expansion of browser session tests; extract scenario modules to return under 800 lines."],
  ["src-tauri/src/browser/tests/data.rs", "Rust 2024 rustfmt expansion of browser data tests; extract scenario modules to return under 800 lines."],
  ["src-tauri/src/browser/tests/placeholder.rs", "Rust 2024 rustfmt expansion of browser placeholder tests; extract scenario modules to return under 800 lines."],
]);

function sources(directory) {
  if (!fs.existsSync(directory)) return [];
  return fs.readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const file = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      return ignoredDirectories.has(entry.name) || file === visioWasmBuildCache ? [] : sources(file);
    }
    return entry.isFile() && sourceExtension.test(entry.name) ? [file] : [];
  });
}

const files = roots.flatMap((directory) => sources(path.join(root, directory)));
const oversized = [];
for (const file of files) {
  const relative = path.relative(root, file).split(path.sep).join("/");
  if (exceptions.has(relative)) continue;
  const source = fs.readFileSync(file, "utf8");
  const lines = source ? source.split("\n").length - Number(source.endsWith("\n")) : 0;
  if (lines > maximumLines) oversized.push({ file: relative, lines });
}

if (oversized.length) {
  console.error(`Source files must stay within ${maximumLines} physical lines (AGENTS.md).`);
  for (const { file, lines } of oversized.sort((a, b) => b.lines - a.lines)) {
    console.error(`  ${file}: ${lines} lines; extract a responsibility with its state and lifecycle.`);
  }
  process.exitCode = 1;
} else {
  console.log(`Source size checks passed: ${files.length} files; ${exceptions.size} documented declarative/generated exceptions.`);
}
