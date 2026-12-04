// The local candidate opts in with an archive directory. No build or editor fetches upstream code.
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { cpSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";

const here = dirname(fileURLToPath(import.meta.url));
const shared = resolve(here, "../../src-tauri/crates/taomni-plugin-api/frontend/craft");
export function craftCandidate(app, normalEntry, output) {
  const archives = process.env.TAOFFICE_CRAFT_ARCHIVES;
  if (!archives) return { entry: normalEntry, plugins: [] };
  return {
    entry: join(dirname(normalEntry), "CraftEntry.jsx"),
    plugins: [{
      name: "taoffice-craft-" + app,
      async writeBundle() {
        const temp = mkdtempSync(join(tmpdir(), app + "-"));
        try {
          const dir = execFileSync("python3", [join(here, "unpack.py"), app, archives, temp], { encoding: "utf8" }).trim();
          const files = readdirSync(dir);
          const glue = files.find((file) => file.startsWith(app + "-web-") && file.endsWith(".js"));
          const wasm = files.find((file) => file.endsWith(".wasm"));
          const adapter = readFileSync(join(shared, "craftFrame.js"), "utf8");
          const main = join(dir, "frame.js");
          writeFileSync(main, `import init from "./${glue}";\n${adapter}\nconnectCraft("${app}", init);`);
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
<canvas id="${app}_canvas" data-host="page"></canvas><script>${code}</script>`);
          cpSync(join(dir, wasm), join(output, "craft-editor.wasm"));
          const notices = files.filter((file) => /^(?:NOTICE$|LICENSE-|OFL-|ATTRIBUTION\.md$)/.test(file)).sort();
          writeFileSync(join(output, "Craft-NOTICES.txt"), notices.map((file) =>
            file + "\n" + readFileSync(join(dir, file), "utf8")).join("\n\n"));
        } finally {
          rmSync(temp, { recursive: true, force: true });
        }
      },
    }],
  };
}
