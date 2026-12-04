import { craftCandidate } from "../../../scripts/taoffice-craft/build.mjs";
import { cpSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const require = createRequire(import.meta.url);
const packages = dirname(require.resolve("@betteroffice/xlsx"));
const output = fileURLToPath(new URL("./dist/frontend", import.meta.url));

const craft = craftCandidate("gridcraft", fileURLToPath(new URL("./renderer/ExcelViewer.jsx", import.meta.url)), output);

export default defineConfig({
  base: "./",
  publicDir: false,
  plugins: [...craft.plugins, {
    name: "taoffice-excel-frontend",
    enforce: "pre",
    resolveId(source) {
      if (["react", "react/jsx-runtime", "react-dom"].includes(source)) return `\0taoffice-excel:${source}`;
    },
    load(id) {
      if (id === "\0taoffice-excel:react/jsx-runtime") {
        return "export const { Fragment, jsx, jsxs } = globalThis.__taomniHost.jsxRuntime;";
      }
      if (id === "\0taoffice-excel:react-dom") {
        return "export const { createPortal } = globalThis.__taomniHost.ReactDOM;";
      }
      if (id === "\0taoffice-excel:react") {
        return "export default globalThis.__taomniHost.React; export const { createContext, createElement, forwardRef, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } = globalThis.__taomniHost.React;";
      }
    },
    writeBundle() {
      cpSync(join(packages, "generated", "xlsx_wasm_lean_bg.wasm"), join(output, "xlsx-wasm.wasm"));
      cpSync(join(packages, "..", "LICENSE"), join(output, "BetterOffice-LICENSE"));
      cpSync(join(packages, "..", "LICENSES"), join(output, "BetterOffice-LICENSES"), { recursive: true });
    },
  }],
  build: {
    outDir: output,
    emptyOutDir: true,
    target: ["chrome105", "safari16"],
    lib: {
      entry: craft.entry,
      formats: ["es"],
      fileName: () => "index.js",
    },
  },
  worker: {
    format: "es",
    rolldownOptions: { output: { entryFileNames: "[name].txt", codeSplitting: false } },
  },
  oxc: {
    jsx: { runtime: "automatic" },
  },
});
