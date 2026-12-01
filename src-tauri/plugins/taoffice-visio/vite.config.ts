import { appendFileSync, cpSync, readFileSync } from "node:fs";
import { createRequire, findPackageJSON } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { defineConfig } from "vite";
import { writeDrawioEditor } from "./editor/bundle.ts";

const outDir = fileURLToPath(new URL("./dist/frontend", import.meta.url));
const wasmBuild = fileURLToPath(new URL("./wasm/.build", import.meta.url));
const assets = ["visio.wasm", "visio-icu.dat", "visio-third-party-notices.txt"];
const pdfEntry = pathToFileURL(createRequire(import.meta.url).resolve("@cantoo/pdf-lib"));
const notices: Array<[string, string, string | URL]> = [
  ["fflate", "LICENSE", import.meta.url], ["@cantoo/pdf-lib", "LICENSE.md", import.meta.url],
  ["culori", "LICENSE", pdfEntry], ["html-entities", "LICENSE", pdfEntry],
  ["node-html-better-parser", "LICENSE", pdfEntry], ["tslib", "LICENSE.txt", pdfEntry],
  ["dompurify", "LICENSE", import.meta.url],
];

export default defineConfig({
  publicDir: false,
  plugins: [{
    name: "taoffice-visio-host",
    enforce: "pre",
    resolveId(id) {
      if (["react", "react-dom", "react/jsx-runtime", "lucide-react"].includes(id)) return `\0taoffice-visio:${id}`;
    },
    load(id) {
      if (id === "\0taoffice-visio:react") {
        return "const React = globalThis.__taomniHost.React; export default React; export const { useEffect, useId, useLayoutEffect, useRef, useState } = React;";
      }
      if (id === "\0taoffice-visio:react/jsx-runtime") {
        return "export const { Fragment, jsx, jsxs } = globalThis.__taomniHost.jsxRuntime;";
      }
      if (id === "\0taoffice-visio:react-dom") return "export const { createPortal } = globalThis.__taomniHost.ReactDOM;";
      if (id === "\0taoffice-visio:lucide-react") return "export const { Loader2, X } = globalThis.__taomniHost.icons;";
    },
    writeBundle() {
      for (const asset of assets) cpSync(join(wasmBuild, asset), join(outDir, asset));
      writeDrawioEditor(outDir);
      for (const [name, file, owner] of notices) {
        const manifest = findPackageJSON(name, owner);
        if (!manifest) this.error(`Missing package manifest for ${name}`);
        const license = join(dirname(manifest), file);
        appendFileSync(join(outDir, "visio-third-party-notices.txt"), `\n${name}\n${readFileSync(license, "utf8")}`);
      }
    },
  }],
  build: {
    outDir,
    emptyOutDir: true,
    target: ["chrome105", "safari16"],
    lib: {
      entry: fileURLToPath(new URL("./renderer/VisioViewer.jsx", import.meta.url)),
      formats: ["es"],
      fileName: () => "index.js",
    },
    rolldownOptions: { platform: "browser", output: { codeSplitting: false } },
  },
  oxc: {
    jsx: { runtime: "automatic" },
  },
});
