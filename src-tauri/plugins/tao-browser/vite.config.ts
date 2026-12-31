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
    name: "taomni-tao-browser-host",
    enforce: "pre",
    resolveId(id) {
      return Object.hasOwn(runtime, id) ? "\0tao-browser:" + id : undefined;
    },
    load(id) {
      if (id.startsWith("\0tao-browser:")) return runtime[id.slice("\0tao-browser:".length) as keyof typeof runtime];
    },
  }],
  oxc: { jsx: { runtime: "automatic" } },
  build: {
    outDir,
    emptyOutDir: true,
    target: ["chrome105", "safari16"],
    lib: {
      entry: fileURLToPath(new URL("./renderer/BrowserView.tsx", import.meta.url)),
      formats: ["es"],
      fileName: () => "index.js",
    },
    rolldownOptions: { platform: "browser", output: { codeSplitting: false } },
  },
});
