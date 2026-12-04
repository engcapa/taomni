import { craftCandidate } from "../../../scripts/taoffice-craft/build.mjs";
import { createHash } from "node:crypto";
import { cpSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { build, defineConfig } from "vite";

const outDir = fileURLToPath(new URL("./dist/frontend/", import.meta.url));
const rendererEntry = fileURLToPath(new URL("./renderer/PresentationViewer.jsx", import.meta.url));
const canvasEntry = fileURLToPath(new URL("./renderer/slideEngine.js", import.meta.url));
const converter = fileURLToPath(new URL("./legacy-ppt-wasm/target/frontend/", import.meta.url));
const modules = new URL("../../../node_modules/", import.meta.url);
const engine = dirname(createRequire(import.meta.url).resolve("@betteroffice/pptx"));
const licenses = [
  ["officeparser/LICENSE", "OfficeParser-LICENSE.txt"],
  ["pptxviewjs/LICENSE", "PPTXViewJS-LICENSE.txt"],
  ["chart.js/LICENSE.md", "Chart.js-LICENSE.txt"],
  ["jszip/LICENSE.markdown", "JSZip-LICENSE.txt"],
  ["pptxgenjs/LICENSE", "PptxGenJS-LICENSE.txt"],
];

function writeSandboxDocument() {
  const script = readFileSync(join(outDir, "slide-engine.js"), "utf8").replace(/\r\n?/g, "\n");
  if (/<\/script|<!--/i.test(script)) throw new Error("Slide engine contains an HTML script delimiter");
  const digest = createHash("sha256").update(script).digest("base64");
  const policy = `default-src 'none'; script-src 'sha256-${digest}'; img-src blob: data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'`;
  writeFileSync(join(outDir, "slide-engine.sandbox.html"), `<!doctype html>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="${policy}">
<script>${script}</script>`);
}

const craft = craftCandidate("deckcraft", rendererEntry, outDir);

export default defineConfig({
  base: "./",
  publicDir: false,
  plugins: [...craft.plugins, {
    name: "taoffice-ppt-preview-bundle",
    enforce: "pre",
    resolveId(id) {
      if (id === "react" || id === "react-dom" || id === "react/jsx-runtime") return "\0taoffice-ppt:" + id;
    },
    load(id) {
      if (id === "\0taoffice-ppt:react") {
        return "export default globalThis.__taomniHost.React; export const { createContext, createElement, forwardRef, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef } = globalThis.__taomniHost.React;";
      }
      if (id === "\0taoffice-ppt:react-dom") {
        return "export const { createPortal } = globalThis.__taomniHost.ReactDOM;";
      }
      if (id === "\0taoffice-ppt:react/jsx-runtime") {
        return "export const { Fragment, jsx, jsxs } = globalThis.__taomniHost.jsxRuntime;";
      }
    },
    async writeBundle() {
      await build({
        configFile: false,
        publicDir: false,
        build: {
          outDir,
          emptyOutDir: false,
          target: ["chrome105", "safari16"],
          lib: { entry: canvasEntry, name: "TaOfficeSlidePreview", formats: ["iife"], fileName: () => "slide-engine.js" },
          rolldownOptions: { platform: "browser", output: { codeSplitting: false } },
        },
      });
      mkdirSync(outDir, { recursive: true });
      writeSandboxDocument();
      cpSync(join(engine, "generated", "pptx_wasm_lean_bg.wasm"), join(outDir, "presentation-wasm.wasm"));
      cpSync(join(engine, "..", "LICENSE"), join(outDir, "BetterOffice-LICENSE"));
      cpSync(join(engine, "..", "LICENSES"), join(outDir, "BetterOffice-LICENSES"), { recursive: true });
      for (const name of ["ppt-converter_bg.wasm", "ppt-converter-NOTICES.txt"]) {
        cpSync(join(converter, name), join(outDir, name));
      }
      for (const [upstream, destination] of licenses) {
        cpSync(fileURLToPath(new URL(upstream, modules)), join(outDir, destination));
      }
    },
  }],
  build: {
    outDir,
    emptyOutDir: true,
    target: ["chrome105", "safari16"],
    lib: { entry: craft.entry, formats: ["es"], fileName: () => "index.js" },
    rolldownOptions: { platform: "browser", output: { codeSplitting: false } },
  },
  worker: {
    format: "es",
    rolldownOptions: { output: { entryFileNames: "[name].txt", codeSplitting: false } },
  },
  oxc: {
    jsx: { runtime: "automatic" },
  },
});
