import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  MAX_IMPORT_OUTPUT_BYTES,
  canImport,
  extractImportExtension,
  generateMarkdown,
  htmlToMarkdown,
  importMarkdown,
} from "./importDocuments";
import { viewerReadBytes, viewerReadText } from "../../../lib/viewer";
import { localCreateEntry } from "../../../lib/explorer";
import { openFile } from "../../../lib/openFile";

vi.mock("../../../lib/viewer", () => ({ viewerReadText: vi.fn(), viewerReadBytes: vi.fn() }));
vi.mock("../../../lib/explorer", () => ({ localCreateEntry: vi.fn() }));
vi.mock("../../../lib/openFile", () => ({ openFile: vi.fn() }));

const VALID_PNG_BYTES = new Uint8Array([
  0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a,
  0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
]);
const VALID_PNG_B64 = btoa(String.fromCharCode(...VALID_PNG_BYTES));

describe("importDocuments", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("parses extensions strictly on basenames and rejects extensionless and dotfiles", () => {
    expect(extractImportExtension("/tmp/foo.dir/README")).toBeNull();
    expect(extractImportExtension("/tmp/.md")).toBeNull();
    expect(extractImportExtension(".txt")).toBeNull();
    expect(extractImportExtension("/tmp/REPORT.MD")).toBe("md");
    expect(extractImportExtension("C:\\docs\\Photo.JPG")).toBe("jpg");

    expect(canImport("/tmp/foo.dir/README")).toBe(false);
    expect(canImport("/tmp/.md")).toBe(false);
    expect(canImport("/tmp/REPORT.MD")).toBe(true);
    expect(canImport("C:\\docs\\Photo.JPG")).toBe(true);
  });

  it("imports HTML headings, lists, tables and safe links while stripping obfuscated/forged URLs", () => {
    const md = htmlToMarkdown(
      `<h1>Notes</h1>`
      + `<ul><li><a href="a.md">Next [1]</a></li>`
      + `<li><a href="java&#x09;script:alert(1)">Bad Tab</a></li>`
      + `<li><a href=" file:///etc/passwd">Local</a></li>`
      + `<li><img alt="Good [img]" src="data:image/png;base64,${VALID_PNG_B64}"></li>`
      + `<li><img alt="Forged" src="data:image/png;base64,${btoa("not-a-png-header")}"></li>`
      + `<li><img alt="HtmlData" src="data:text/html;base64,${btoa("<script>x</script>")}"></li></ul>`
      + `<script>alert(1)</script><table><tr><td>Name</td></tr></table>`,
    );
    expect(md).toContain("# Notes");
    expect(md).toContain("- [Next \\[1\\]](<a.md>)");
    expect(md).toContain("- Bad Tab");
    expect(md).not.toContain("javascript:");
    expect(md).not.toContain("file://");
    expect(md).toContain(`![Good \\[img\\]](<data:image/png;base64,${VALID_PNG_B64}>)`);
    expect(md).not.toContain("not-a-png-header");
    expect(md).toContain("- Forged");
    expect(md).toContain("- HtmlData");
    expect(md).not.toContain("data:text/html");
    expect(md).toContain("| Name |");
    expect(md).not.toContain("alert");
  });

  it("merges selected files in order, refuses truncated input, and enforces exact UTF-8 byte limits", async () => {
    vi.mocked(viewerReadText).mockImplementation(async (path) => ({
      content: path === "a.txt" ? "plain" : "<p><strong>rich</strong></p>",
      truncated: path === "large.md",
    } as Awaited<ReturnType<typeof viewerReadText>>));
    expect(await importMarkdown(["a.txt", "b.html"])).toBe("## a.txt\n\nplain\n\n---\n\n## b.html\n\n**rich**");
    await expect(importMarkdown(["a.txt", "large.md"])).rejects.toThrow("large.md");

    const exact = "## a.txt\n\nplain\n\n---\n\n## b.html\n\n**rich**";
    const exactBytes = new TextEncoder().encode(exact).length;
    expect(await importMarkdown(["a.txt", "b.html"], exactBytes)).toBe(exact);
    await expect(importMarkdown(["a.txt", "b.html"], exactBytes - 1)).rejects.toThrow(/byte limit/i);
  });

  it("validates image signatures on direct image file imports", async () => {
    vi.mocked(viewerReadBytes).mockResolvedValueOnce({
      bytes: Array.from(new TextEncoder().encode("fake-png")),
      mime: "image/png",
      size: 8,
    });
    await expect(importMarkdown(["/tmp/forged.png"])).rejects.toThrow(/Invalid image signature/i);

    vi.mocked(viewerReadBytes).mockResolvedValueOnce({
      bytes: Array.from(VALID_PNG_BYTES),
      mime: "image/png",
      size: VALID_PNG_BYTES.length,
    });
    expect(await importMarkdown(["/tmp/ok.png"])).toBe(`![ok.png](data:image/png;base64,${VALID_PNG_B64})`);
  });

  it("retries sequentially with numbered names on already_exists and opens only the created path", async () => {
    vi.mocked(viewerReadText).mockResolvedValue({
      content: "hello",
      truncated: false,
    } as Awaited<ReturnType<typeof viewerReadText>>);
    vi.mocked(localCreateEntry)
      .mockRejectedValueOnce(new Error("already_exists: /docs/note-import.md"))
      .mockRejectedValueOnce(new Error("already_exists: /docs/note-import-2.md"))
      .mockResolvedValueOnce("/docs/note-import-3.md");
    vi.mocked(openFile).mockResolvedValue(undefined);

    const created = await generateMarkdown(["/src/note.txt"], "/docs");
    expect(created).toBe("/docs/note-import-3.md");
    const calls = vi.mocked(localCreateEntry).mock.calls;
    expect(calls.map(([dir, name, isDir]) => [dir, name, isDir])).toEqual([
      ["/docs", "note-import.md", false],
      ["/docs", "note-import-2.md", false],
      ["/docs", "note-import-3.md", false],
    ]);
    expect(new TextDecoder().decode(calls[2][3])).toBe("hello");
    expect(openFile).toHaveBeenCalledTimes(1);
    expect(openFile).toHaveBeenCalledWith("/docs/note-import-3.md", { context: "explorer", mode: "taomni" });
  });

  it("does not retry non-collision errors and stops when unique attempts are exhausted", async () => {
    vi.mocked(viewerReadText).mockResolvedValue({
      content: "hello",
      truncated: false,
    } as Awaited<ReturnType<typeof viewerReadText>>);

    vi.mocked(localCreateEntry).mockRejectedValueOnce(new Error("permission_denied: /docs"));
    await expect(generateMarkdown(["/src/note.txt"], "/docs")).rejects.toThrow("permission_denied");
    expect(localCreateEntry).toHaveBeenCalledTimes(1);
    expect(openFile).not.toHaveBeenCalled();

    vi.mocked(localCreateEntry).mockReset();
    vi.mocked(localCreateEntry).mockRejectedValue(new Error("already_exists: collision"));
    await expect(generateMarkdown(["/src/note.txt"], "/docs", { maxAttempts: 3 })).rejects.toThrow(/after 3 attempts/i);
    expect(localCreateEntry).toHaveBeenCalledTimes(3);
    expect(openFile).not.toHaveBeenCalled();
  });

  it("rejects merged outputs exceeding 4 MiB before touching disk", async () => {
    const bigChunk = "a".repeat(2 * 1024 * 1024);
    vi.mocked(viewerReadText).mockResolvedValue({
      content: bigChunk,
      truncated: false,
    } as Awaited<ReturnType<typeof viewerReadText>>);
    await expect(generateMarkdown(["/src/a.txt", "/src/b.txt"], "/docs")).rejects.toThrow(
      new RegExp(`${MAX_IMPORT_OUTPUT_BYTES}`),
    );
    expect(localCreateEntry).not.toHaveBeenCalled();
  });
});
