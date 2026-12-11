import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build, defineConfig } from "vite";
import { findPackageJSON } from "node:module";

const here = dirname(fileURLToPath(import.meta.url));
const shared = resolve(here, "../../src-tauri/crates/taomni-plugin-api/frontend/craft");
export function craftConfig(app, moduleUrl) {
  const root = dirname(fileURLToPath(moduleUrl));
  const output = join(root, "dist/frontend");
  const converter = { wordcraft: "doc", deckcraft: "ppt" }[app];
  const converterRoot = process.env.TAOFFICE_LEGACY_WASM_ROOT;
  const converterOutput = converter && (converterRoot
    ? resolve(converterRoot, converter, "frontend")
    : join(root, `legacy-${converter}-wasm/target/frontend`));
  return defineConfig({
    base: "./", publicDir: false,
    resolve: { alias: converterOutput ? {
      "taoffice-legacy-wasm": join(converterOutput, `${converter}-converter.js`),
    } : {} },
    build: { outDir: output, emptyOutDir: true, target: ["safari16", "chrome105"],
      lib: { entry: join(root, "renderer/CraftEntry.jsx"), formats: ["es"], fileName: () => "index.js" },
      rolldownOptions: { platform: "browser", output: { codeSplitting: false } } },
    worker: { format: "es", rolldownOptions: { output: { entryFileNames: "[name].txt", codeSplitting: false } } },
    oxc: { jsx: { runtime: "automatic" } },
    plugins: [{
      name: "taoffice-" + app, enforce: "pre",
      resolveId(id) {
        if (["react", "react-dom", "react/jsx-runtime"].includes(id)) return "\0craft:" + id;
      },
      load(id) {
        if (id === "\0craft:react/jsx-runtime") return "export const { Fragment, jsx, jsxs } = globalThis.__taomniHost.jsxRuntime;";
        if (id === "\0craft:react") return "export default globalThis.__taomniHost.React; export const { createElement, createContext, forwardRef, useContext, useId, useLayoutEffect, useMemo, useRef, useEffect, useState } = globalThis.__taomniHost.React;";
        if (id === "\0craft:react-dom") return "export const { createPortal } = globalThis.__taomniHost.ReactDOM;";

      },
      async writeBundle() {
        const temp = mkdtempSync(join(tmpdir(), app + "-"));
        try {
          const dir = execFileSync("python3", [join(here, "unpack.py"), app, temp], { encoding: "utf8" }).trim();
          execFileSync("python3", [join(here, "compile.py"), app, temp], { stdio: "inherit" });
          const bindings = join(temp, "bindings");
          const glue = "editor.js";
          // Vite library mode otherwise embeds another base64 copy of the WASM
          // in the sandbox HTML. The host always supplies the signed module bytes.
          const bindingPath = join(bindings, glue);
          const bindingsSource = readFileSync(bindingPath, "utf8");
          const external = bindingsSource.replace(/new URL\(['"]editor_bg\.wasm['"], import\.meta\.url\)/g, '"editor_bg.wasm"');
          if (external === bindingsSource) throw new Error("Could not identify the wasm-bindgen fallback URL");
          writeFileSync(bindingPath, external);
          const adapter = ["craftLocale.js", "craftDocumentOpen.js", "craftFrame.js"]
            .map((file) => readFileSync(join(shared, file), "utf8")).join("\n");
          const main = join(bindings, "frame.js");
          const usesFonts = ["wordcraft", "deckcraft", "gridcraft", "pdfcraft"].includes(app);
          const exports = app === "pdfcraft"
            ? ", { openWorkspacePdf, hasDocumentFont, addDocumentFont }"
            : usesFonts ? ", { hasDocumentFont, addDocumentFont }" : "";
          const fonts = usesFonts ? "{ hasDocumentFont, addDocumentFont }" : "null";
          const workspace = app === "pdfcraft" ? readFileSync(join(shared, "pdfWorkspaceFrame.js"), "utf8") : "";
          const start = app === "pdfcraft" ? `if (location.hash === "#workspace") connectPdfWorkspace(init, openWorkspacePdf, ${fonts}); else ` : "";
          writeFileSync(main, `import init${exports} from "./${glue}";\n${adapter}\n${workspace}\n${start}connectCraft("${app}", init, ${fonts});`);
          const compiled = await build({
            configFile: false, publicDir: false, logLevel: "warn",
            build: { target: ["safari16", "chrome105"], write: false,
              lib: { entry: main, name: "TaOfficeCraftFrame", formats: ["iife"] },
              rolldownOptions: { output: { codeSplitting: false } } },
          });
          const code = compiled[0].output[0].code.replace(/<\/script/gi, "<\\/script");
          const hash = createHash("sha256").update(code).digest("base64");
          const policy = `default-src 'none'; script-src 'sha256-${hash}' 'wasm-unsafe-eval'; style-src 'unsafe-inline'; img-src data: blob:; base-uri 'none'; form-action 'none'`;
          writeFileSync(join(output, "craft-editor.sandbox.html"), `<!DOCTYPE html><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="${policy}">
<style>html,body,canvas{margin:0;width:100%;height:100%;display:block;overflow:hidden}</style>
<canvas id="${app === "pdfcraft" ? app : app + "_canvas"}" data-host="page" data-taoffice-embedded></canvas><script>${code}</script>`);
          cpSync(join(bindings, "editor_bg.wasm"), join(output, "craft-editor.wasm"));
          const notices = [readFileSync(join(here, "fonts/DroidSansFallback-LICENSE.txt"), "utf8")];
          const localeNotice = join(temp, "i18n-notices.txt");
          if (existsSync(localeNotice)) notices.push("craft-i18n\n" + readFileSync(localeNotice, "utf8"));
          function collect(folder, relative = "") {
            for (const entry of readdirSync(folder, { withFileTypes: true })) {
              const name = relative + entry.name;
              if (entry.isDirectory()) collect(join(folder, entry.name), name + "/");
              else if (/^(?:NOTICE|LICENSE|OFL-|ATTRIBUTION|licenses\/)|^models\/.*\.txt$/i.test(name))
                notices.push(name + "\n" + readFileSync(join(dir, name), "utf8"));
            }
          }
          collect(dir);
          for (const [pkg, license] of [["fflate", "LICENSE"],
            ...(app === "pdfcraft" ? [["@cantoo/pdf-lib", "LICENSE.md"]] : []),
            ...(["wordcraft", "deckcraft"].includes(app) ? [["officeparser", "LICENSE"], ["jszip", "LICENSE.markdown"],
              ...(app === "deckcraft" ? [["pptxgenjs", "LICENSE"]] : [["rtf.js", "LICENSE"]])] : [])]) {
            const file = join(dirname(findPackageJSON(pkg, moduleUrl)), license);
            notices.push(pkg + "\n" + readFileSync(file, "utf8"));
          }
          if (app === "pdfcraft") {
            for (const name of ["text-recognition", "text-detection"])
              cpSync(join(dir, "models", name + ".onnx"), join(output, name + ".onnx"));
          }
          if (converterOutput) {
            for (const suffix of ["_bg.wasm", "-NOTICES.txt"]) {
              const name = converter + "-converter" + suffix;
              cpSync(join(converterOutput, name), join(output, name));
            }
          }
          writeFileSync(join(output, "Craft-NOTICES.txt"), notices.sort().join("\n\n"));
        } finally {
          rmSync(temp, { recursive: true, force: true });
        }
      },
    }],
  });
}
