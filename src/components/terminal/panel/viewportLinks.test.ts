import { describe, expect, it } from "vitest";
import type { Terminal } from "@xterm/xterm";
import { terminalTarget, viewportLinks } from "./viewportLinks";

describe("terminal viewport targets", () => {
  it("excludes scrollback and future rows, joins soft wraps and deduplicates", () => {
    const lines = ["/history", "https://example.org/long", "/path ./notes.txt ./notes.txt", '"/tmp/a b/"', "/future"];
    const terminal = { rows: 3, buffer: { active: {
      viewportY: 1,
      getLine: (index: number) => ({ isWrapped: index === 2, translateToString: () => lines[index] }),
    } } } as unknown as Terminal;
    expect(viewportLinks(terminal, "/root", false).map((link) => link.path)).toEqual([
      "https://example.org/long/path", "/root/notes.txt", "/tmp/a b/",
    ]);
  });

  it("keeps SSH paths in the remote namespace", () => {
    expect(terminalTarget("~/work/a.txt", "/home/user", true)?.path).toBe("~/work/a.txt");
    expect(terminalTarget("/etc/hosts", null, true)?.path).toBe("/etc/hosts");
    expect(terminalTarget("file:///tmp/data.txt", null, true)).toBeNull();
  });

  it("keeps Windows paths and source positions", () => {
    expect(terminalTarget('"D:/a b/report.md:45"', null, false)).toMatchObject({ path: "D:/a b/report.md", line: 45 });
  });

  it.each(["javascript:alert(1)", "https://user:pass@example.org", "data:text/html,text", "plain"])(
    "excludes %s", (value) => expect(terminalTarget(value, "/home/user", false)).toBeNull(),
  );
});

it("omits clipped logical lines and keeps a real space inside a soft wrap", () => {
  const values = ["hidden", "/clipped.txt", "/tmp/QA ", "spaced.txt", "/bottom", "/clipped.txt"];
  const terminal = { rows: 4, buffer: { active: {
    viewportY: 1,
    getLine: (i: number) => ({
      isWrapped: [1, 3, 5].includes(i),
      translateToString: (trim: boolean) => {
        expect(i).toBeLessThan(5);
        return trim ? values[i].trimEnd() : values[i];
      },
    }),
  } } } as unknown as Terminal;
  expect(viewportLinks(terminal, "/tmp", false).map((item) => item.path)).toEqual(["/tmp/QA spaced.txt"]);
});
