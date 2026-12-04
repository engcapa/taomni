import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { findPackageJSON } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));

export function writeDrawioEditor(outDir: string) {
  const stage = mkdtempSync(join(tmpdir(), "taoffice-visio-editor-"));
  try {
    execFileSync(process.env.TAOMNI_PYTHON ?? "python3",
      [join(here, "build.py"), join(here, ".build"), stage], { stdio: "inherit" });
    const fflate = dirname(findPackageJSON("fflate", import.meta.url)!);
    const sources = [
      join(here, "prelude.js"),
      join(fflate, "umd", "index.js"),
      ...["app.min.js", "shapes-14-6-5.min.js", "stencils.min.js", "extensions.min.js"]
        .map((file) => join(stage, file)),
      join(here, "assets.js"),
      join(here, "menu.js"),
      join(here, "frame.js"),
    ];
    const scripts = sources.map((file) => readFileSync(file, "utf8").replace(/\r\n?/g, "\n")
      .replaceAll("<!--", "\\x3c!--"));
    if (scripts.some((script) => /<\/script/i.test(script))) throw new Error("Invalid diagrams.net script delimiter");
    const hashes = scripts.map((script) => "'sha256-" + createHash("sha256").update(script).digest("base64") + "'");
    const policy = "default-src 'none'; script-src " + hashes.join(" ")
      + "; img-src data: blob:; font-src data: blob:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'";
    const css = readFileSync(join(here, "editor.css"), "utf8");
    writeFileSync(join(outDir, "drawio-editor.sandbox.html"), '<!doctype html><html><head><meta charset="utf-8">'
      + '<meta http-equiv="Content-Security-Policy" content="' + policy + '"><style>' + css + "</style></head>"
      + '<body class="geEditor geClassic">' + scripts.map((script) => "<script>" + script + "</script>").join("\n")
      + "</body></html>");
    for (const file of ["drawio-resources.zip", "LICENSE.diagrams-net.txt"]) {
      cpSync(join(stage, file), join(outDir, file));
    }
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
}
