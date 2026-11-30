import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

export default defineConfig({
  base: "./",
  publicDir: false,
  plugins: [{
    name: "taoffice-project-host",
    enforce: "pre",
    resolveId(source) {
      if (["react", "react/jsx-runtime", "react-dom"].includes(source)) return `\0taoffice-project:${source}`;
    },
    load(id) {
      if (id === "\0taoffice-project:react/jsx-runtime") {
        return "export const { Fragment, jsx, jsxs } = globalThis.__taomniHost.jsxRuntime;";
      }
      if (id === "\0taoffice-project:react-dom") {
        return "export const { createPortal } = globalThis.__taomniHost.ReactDOM;";
      }
      if (id === "\0taoffice-project:react") {
        return "export default globalThis.__taomniHost.React; export const { createContext, createElement, forwardRef, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } = globalThis.__taomniHost.React;";
      }
    },
  }],
  build: {
    outDir: fileURLToPath(new URL("./dist/frontend", import.meta.url)),
    emptyOutDir: true,
    target: ["chrome105", "safari16"],
    lib: {
      entry: fileURLToPath(new URL("./renderer/ProjectViewer.jsx", import.meta.url)),
      formats: ["es"],
      fileName: () => "index.js",
    },
  },
  oxc: { jsx: { runtime: "automatic" } },
});
