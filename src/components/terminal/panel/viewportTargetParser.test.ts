import { describe, expect, it } from "vitest";
import { parseViewportTargets } from "./viewportTargetParser";

const windows = (lines: string[]) => parseViewportTargets(lines, { cwd: "C:\\work", remote: false, platform: "windows" });
describe("viewport path identity", () => {
  it("uses directory evidence across aliases, ancestor paths, local and remote shells", () => {
    expect(windows([".git", "C:/work/build.v2", "c:/WORK/build.v2/src/main.ts", "C:/work/README", "README/"]))
      .toMatchObject([{ kind: "path" }, { kind: "directory" }, { kind: "path" }, { kind: "directory" }]);
    for (const platform of ["linux", "macos", "windows"] as const) {
      const items = parseViewportTargets(["/tmp/docs.txt", "/tmp/docs.txt/index", "/tmp/.env", "/tmp/.git/"],
        { cwd: "/tmp", remote: platform === "windows", platform });
      expect(items.map((item) => item.kind)).toEqual(["directory", "path", "path", "directory"]);
    }
  });
  it("merges separator, case, directory and drive aliases, keeping native spelling", () => {
    const items = windows(["C:\\work\\Report.md", "c:/work/report.md", "C:/work/Report.md", "C:\\work\\src", "C:/work/src/", ".\\src"]);
    expect(items).toMatchObject([
      { path: "C:\\work\\Report.md", occurrences: 3 },
      { path: "C:\\work\\src", kind: "directory", occurrences: 3 },
    ]);
  });
  it("does not split an unquoted absolute path or lose UNC roots", () => {
    const path = "C:\\Program Files\\Taomni\\notes.txt";
    const unc = "\\\\server\\share\\docs\\a.txt";
    expect(windows([path, '"' + path + '"', unc, "//server/share/docs/a.txt"])).toMatchObject([
      { path, occurrences: 2 }, { path: unc, occurrences: 2 },
    ]);
  });
  it("keeps positive line and column together across spellings", () => {
    expect(windows(["C:\\work\\app.ts(24,2)", "app.ts:24:2", "app.ts#L25C3"])).toMatchObject([
      { line: 24, column: 2, occurrences: 2 }, { line: 25, column: 3, occurrences: 1 },
    ]);
  });
  it("merges decoded file, OSC and Git Bash spellings and gates WSL mapping", () => {
    expect(windows(["file:///C:/work/%E4%B8%AD%20A.txt", "/C:/work/中 A.txt", "/c/work/中 A.txt"]))
      .toMatchObject([{ path: "C:\\work\\中 A.txt", occurrences: 3 }]);
    expect(windows(["/mnt/d/a.txt"])[0].blocked).toBe("unmapped");
    expect(parseViewportTargets(["/mnt/d/a.txt"], { remote: false, platform: "windows", cwd: null, wsl: true })[0].path).toBe("D:\\a.txt");
  });
  it("retains balanced URL punctuation, order, escapes and fragment", () => {
    const href = "https://example.org:8443/docs/Windows_(OS)?q=%20&n=1#A";
    expect(windows(["(" + href + ")。", href, href.replace("#A", "#B")])).toMatchObject([
      { path: href, occurrences: 2 }, { path: href.replace("#A", "#B") },
    ]);
  });
  it("rejects options, credentials, pseudo protocols, devices and root escapes as a whole", () => {
    expect(windows(["PS C:\\work>", "javascript:alert('x')", "https://name:pass@example.org/a.txt",
      "data:text/html,evil.txt", "--log=/tmp/file.txt", "\\\\?\\C:\\foo", "\\\\.\\COM1", "C:/../a", "//host/share/../a.txt"])).toEqual([]);
  });
  it("never mixes remote and local identities", () => {
    const remote = { cwd: "/tmp", remote: true, platform: "windows" as const };
    expect(parseViewportTargets(["file:///tmp/q.txt", "./A", "/tmp/a", "~/a"], remote).map((x) => x.path))
      .toEqual(["/tmp/A", "/tmp/a", "~/a"]);
    expect(parseViewportTargets(["./a.txt"], { ...remote, cwd: null })).toEqual([]);
  });
  it("does not rediscover quoted arguments inside rejected tokens", () => {
    expect(windows([
      'tool --out="C:\\private notes.txt" --input=\'secret.txt\'',
      'javascript:window.open("https://example.org/private")',
      "data:text/plain,'private.txt'",
      "file:////server/share/private.txt",
    ])).toEqual([]);
  });
  it("retains source positions after a quoted path and separates the next target", () => {
    expect(windows(['"C:\\work\\my app.ts":15:3 ./next.txt'])).toMatchObject([
      { path: "C:\\work\\my app.ts", line: 15, column: 3 },
      { path: "C:\\work\\next.txt" },
    ]);
  });
  it("discards a truncated quoted echo without joining hard breaks or hiding real output", () => {
    const rows = ['runner % echo "./QA spaced.tx', 't"', "./QA spaced.txt", "echo 'partial.md"];
    expect(parseViewportTargets(rows, { cwd: "/work", platform: "macos", remote: false }))
      .toMatchObject([{ path: "/work/QA spaced.txt", occurrences: 1 }]);
    expect(windows(['echo "./QA spaced.txt"', "./QA spaced.txt"]))
      .toMatchObject([{ path: "C:\\work\\QA spaced.txt", occurrences: 2 }]);
  });
});
