import { createHash } from "node:crypto";
import { appendFileSync, cpSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire, findPackageJSON } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { defineConfig } from "vite";

const outDir = fileURLToPath(new URL("./dist/frontend", import.meta.url));
const wasmBuild = fileURLToPath(new URL("./wasm/.build", import.meta.url));
const drawioAssets = new URL("../../crates/taomni-plugin-api/frontend/drawio/vendor/", import.meta.url);
const assets = ["visio.wasm", "visio-icu.dat", "visio-third-party-notices.txt"];
const pdfEntry = pathToFileURL(createRequire(import.meta.url).resolve("@cantoo/pdf-lib"));
const notices: Array<[string, string, string | URL]> = [
  ["fflate", "LICENSE", import.meta.url], ["@cantoo/pdf-lib", "LICENSE.md", import.meta.url],
  ["culori", "LICENSE", pdfEntry], ["html-entities", "LICENSE", pdfEntry],
  ["node-html-better-parser", "LICENSE", pdfEntry], ["tslib", "LICENSE.txt", pdfEntry],
  ["dompurify", "LICENSE", import.meta.url],
];

function writeDrawioEditor() {
  const setup = `
window.mxLoadResources = false;
window.mxLoadStylesheets = false;
for (const key of ['PROXY_URL','STYLE_PATH','SHAPES_PATH','STENCIL_PATH','DRAW_MATH_URL','GRAPH_IMAGE_PATH','mxImageBasePath','mxBasePath']) window[key] = 'about:blank';\n`;
  const engine = readFileSync(new URL("viewer-static.min.js", drawioAssets), "utf8")
    .replaceAll("`<!--", "`\\x3c!--");
  const editor = readFileSync(new URL("./renderer/drawioEditorFrame.js", import.meta.url), "utf8");
  const code = `${setup}${engine}\n${editor}`.replace(/\r\n?/g, "\n");
  if (/<\/script|<!--/i.test(code)) throw new Error("Invalid script delimiter in draw.io sandbox assets");
  const digest = createHash("sha256").update(code).digest("base64");
  const font = readFileSync(new URL("architects-daughter.ttf", drawioAssets)).toString("base64");
  const policy = `default-src 'none'; script-src 'sha256-${digest}'; img-src data:; font-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'`;
  writeFileSync(join(outDir, "drawio-editor.js"), code);
  writeFileSync(join(outDir, "drawio-editor.sandbox.html"), `<!doctype html><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="${policy}">
<style>@font-face{font-family:"Architects Daughter";src:url(data:font/ttf;base64,${font})}html,body{margin:0}#canvas{position:absolute;inset:0;overflow:auto}</style>
<div id="canvas"></div><script>${code}</script>`);
  for (const asset of ["LICENSE.drawio.txt", "LICENSE.architects-daughter.txt"]) {
    cpSync(new URL(asset, drawioAssets), join(outDir, asset));
  }
}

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
      writeDrawioEditor();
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
