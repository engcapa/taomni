// @vitest-environment node
// @ts-expect-error Node builtins are available only to Vitest, outside the desktop DOM types.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { classifyFile, editableFileExtensions } from "./classifyFile";
import { officialDocumentFormats } from "./documentFormats";

const read = (file: string) => readFileSync(new URL(`../../../src-tauri/${file}`, import.meta.url), "utf8");
const extensions = [...new Set([
  ...editableFileExtensions, ...officialDocumentFormats.keys(),
  "gif", "webp", "bmp", "ico", "avif", "tif", "tiff",
  "tar", "tgz", "gz", "bz2", "xz", "zst", "zip", "cbz", "7z", "rar", "apk", "jar",
])].sort();

describe("OS Open With registrations", () => {
  it("advertises the supported families by MIME type on Linux", () => {
    const { deb, rpm } = JSON.parse(read("tauri.linux.conf.json")).bundle.linux;
    for (const template of [deb.desktopTemplate, rpm.desktopTemplate]) {
      expect(read(template)).toContain("Exec={{exec}} %F");
      expect(read(template)).toContain("MimeType={{mime_type}};");
    }
    const types: { ext: string[]; mimeType: string }[] = JSON.parse(read("tauri.linux.conf.json")).bundle.fileAssociations;
    expect([...new Set(types.flatMap((type) => type.ext))].sort()).toEqual(extensions);
    expect(extensions.filter((ext) => classifyFile(`example.${ext}`) === "binary")).toEqual([]);
    const mimes = new Set(types.map((type) => type.mimeType));
    expect(mimes.size).toBe(types.length);
    for (const mime of ["text/plain", "text/markdown", "image/png", "application/pdf", "application/zip", "audio/mpeg", "video/mp4"]) {
      expect(mimes.has(mime)).toBe(true);
    }
  });

  it("declares an alternate macOS viewer", () => {
    const plist = read("Info.plist");
    expect(plist).toMatch(/<key>LSHandlerRank<\/key>\s*<string>Alternate<\/string>/);
    const array = plist.split("<key>CFBundleTypeExtensions</key>")[1].split("</array>")[0];
    expect([...array.matchAll(/<string>(\w+)<\/string>/g)].map((match) => match[1]).sort()).toEqual(extensions);
  });

  it("keeps Windows defaults untouched and quotes paths in both installer formats", () => {
    const windows = JSON.parse(read("tauri.windows.conf.json")).bundle;
    expect(JSON.parse(read("tauri.conf.json")).bundle.fileAssociations).toBeUndefined();
    expect(windows.fileAssociations).toBeUndefined();
    const hooks = read("nsis/hooks.nsh");
    expect(hooks).toContain('"$INSTDIR\\${MAINBINARYNAME}.exe" "%1"');
    expect([...hooks.matchAll(/SupportedTypes" "\.(\w+)"/g)].map((match) => match[1]).sort()).toEqual(extensions);
    expect(windows.windows.wix.componentRefs).toContain("TaomniOpenWith");
    const wix = read(windows.windows.wix.fragmentPaths[0]);
    expect(wix).toContain('&quot;[INSTALLDIR]taomni.exe&quot; &quot;%1&quot;');
    expect(wix.match(/foreach ext in (\S+) /)?.[1].split(";").sort()).toEqual(extensions);
  });
});
