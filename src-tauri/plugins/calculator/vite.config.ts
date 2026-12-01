import { cpSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const outDir = fileURLToPath(new URL("./dist/frontend", import.meta.url));
const runtime = {
  react: "const React = globalThis.__taomniHost.React; export default React; export const {createContext, createElement, forwardRef, useContext, useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState} = React;",
  "react-dom": "export const {createPortal} = globalThis.__taomniHost.ReactDOM;",
  "react/jsx-runtime": "export const {Fragment, jsx, jsxs} = globalThis.__taomniHost.jsxRuntime;",
};

export default defineConfig({
  publicDir: false,
  plugins: [{
    name: "taomni-calculator-host",
    enforce: "pre",
    resolveId(id) {
      return Object.hasOwn(runtime, id) ? "\0calculator:" + id : undefined;
    },
    load(id) {
      if (id.startsWith("\0calculator:")) return runtime[id.slice("\0calculator:".length) as keyof typeof runtime];
    },
    writeBundle() {
      const decimal = dirname(createRequire(import.meta.url).resolve("decimal.js"));
      cpSync(join(decimal, "LICENCE.md"), join(outDir, "Decimal.js-LICENSE.md"));
    },
  }],
  oxc: { jsx: { runtime: "automatic" } },
  build: {
    outDir,
    emptyOutDir: true,
    target: ["chrome105", "safari16"],
    lib: {
      entry: fileURLToPath(new URL("./renderer/CalculatorView.tsx", import.meta.url)),
      formats: ["es"],
      fileName: () => "index.js",
    },
    rolldownOptions: { platform: "browser", output: { codeSplitting: false } },
  },
});
