import { craftCandidate } from "../../../scripts/taoffice-craft/build.mjs";
import { cpSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { defineConfig } from "vite";

const require = createRequire(import.meta.url);
const officeParserDir = dirname(dirname(require.resolve("officeparser/slim")));
const docxDist = dirname(dirname(require.resolve("@betteroffice/docx/yrs")));
const engineRequire = createRequire(require.resolve("@betteroffice/docx/yrs"));
const fontPackage = dirname(dirname(engineRequire.resolve("@betteroffice/fonts")));
const cjkFonts = dirname(require.resolve("taoffice-word-cjk-fonts/package.json"));
const outDir = fileURLToPath(new URL("./dist/frontend", import.meta.url));
const converter = fileURLToPath(new URL("./legacy-doc-wasm/target/frontend", import.meta.url));

const craft = craftCandidate("wordcraft", fileURLToPath(new URL("./renderer/WordViewer.jsx", import.meta.url)), outDir);

export default defineConfig({
  base: "./",
  publicDir: false,
  plugins: [...craft.plugins, {
    name: "taoffice-word-host",
    enforce: "pre",
    resolveId(id) {
      if (id === "react" || id === "react-dom" || id === "react/jsx-runtime") return `\0taoffice-word:${id}`;
    },
    load(id) {
      if (id === "\0taoffice-word:react") {
        return "export default globalThis.__taomniHost.React; export const { createContext, createElement, forwardRef, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef } = globalThis.__taomniHost.React;";
      }
      if (id === "\0taoffice-word:react-dom") {
        return "export const { createPortal } = globalThis.__taomniHost.ReactDOM;";
      }
      if (id === "\0taoffice-word:react/jsx-runtime") {
        return "export const { Fragment, jsx, jsxs } = globalThis.__taomniHost.jsxRuntime;";
      }
    },
    async writeBundle() {
      for (const name of ["doc-converter_bg.wasm", "doc-converter-NOTICES.txt"]) {
        cpSync(join(converter, name), join(outDir, name));
      }
      cpSync(require.resolve("jszip/LICENSE.markdown"), join(outDir, "JSZip-LICENSE.txt"));
      cpSync(require.resolve("rtf.js/LICENSE"), join(outDir, "RTF.js-LICENSE.txt"));
      cpSync(join(officeParserDir, "LICENSE"), join(outDir, "OfficeParser-LICENSE.txt"));
      cpSync(join(docxDist, "generated/edit/docx_edit_bg.wasm"), join(outDir, "word-edit.wasm"));
      cpSync(join(docxDist, "..", "LICENSE"), join(outDir, "BetterOffice-LICENSE"));
      cpSync(join(docxDist, "..", "LICENSES"), join(outDir, "BetterOffice-LICENSES"), { recursive: true });
      const licenses = join(fontPackage, "LICENSES");
      const fontNotices = [readFileSync(join(fontPackage, "LICENSE"), "utf8"), ...readdirSync(licenses).sort()
        .map((name) => name + "\n\n" + readFileSync(join(licenses, name), "utf8"))];
      writeFileSync(join(outDir, "BetterOffice-fonts-NOTICES.txt"), fontNotices.join("\n\n"));
      const fonts = await import(pathToFileURL(engineRequire.resolve("@betteroffice/fonts")).href);
      fonts.configureFontCdn({ baseUrl: false });
      for (const [file, family, bold, italic] of [
        ["normal.ttf", "Carlito", false, false], ["bold.ttf", "Carlito", true, false],
        ["italic.ttf", "Carlito", false, true], ["bold-italic.ttf", "Carlito", true, true],
        ["cjk.otf", "Noto Sans SC", false, false],
      ] as const) {
        const face = fonts.resolveBundledFamilyFace(family, bold, italic);
        const bytes = await fonts.loadBundledFontBytes(face);
        if (!bytes.byteLength) throw new Error(`Could not prepare the local Word font ${family}.`);
        writeFileSync(join(outDir, `word-font-${file}`), new Uint8Array(bytes));
      }
      cpSync(join(cjkFonts, "LICENSES", "OFL-NotoCJK.txt"), join(outDir, "Word-NotoCJK-LICENSE.txt"));
    },
  }],
  build: {
    outDir,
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
    plugins: () => [{
      name: "taoffice-word-offline-engine",
      enforce: "pre",
      resolveId(id) {
        if (id === "taoffice-docx-edit-wasm") return join(docxDist, "wasm-edit.mjs");
        if (id === "@betteroffice/fonts-cjk") return "\0taoffice-word-offline-cjk";
      },
      load(id) {
        if (id === "\0taoffice-word-offline-cjk") return "export const ASSET_URLS = {};";
      },
      transform(code, id) {
        if (!id.startsWith(docxDist.replaceAll("\\", "/") + "/")) return;
        // The Blob Worker receives the signed edit WASM from the renderer before opening the session.
        return code.replace(/new URL\(("\.\/generated\/[^"\n]+\.wasm"),\s*import\.meta\.url\)/gu,
          "new URL(/* @vite-ignore */ $1, import.meta.url)")
          .replace('new Worker(new URL("./docxWorker.mjs",import.meta.url),',
            'new Worker(new URL(/* @vite-ignore */ "./docxWorker.mjs", import.meta.url).href,');
      },
    }],
    // The asset is fetched as bytes before creating a Blob Worker.
    // A static extension also keeps Vite's dev-server transforms out of those bytes.
    rolldownOptions: { output: { entryFileNames: "[name].txt", codeSplitting: false } },
  },
  oxc: {
    jsx: { runtime: "automatic" },
  },
});
