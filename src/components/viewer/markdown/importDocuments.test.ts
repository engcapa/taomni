import { expect, it, vi } from "vitest";
import { htmlToMarkdown, importMarkdown } from "./importDocuments";
import { viewerReadText } from "../../../lib/viewer";

vi.mock("../../../lib/viewer", () => ({ viewerReadText: vi.fn() }));
vi.mock("../../../lib/openFile", () => ({ openFile: vi.fn() }));

it("imports HTML headings, lists, tables and links without scripts", () => {
  const md = htmlToMarkdown('<h1>Notes</h1><ul><li><a href="a.md">Next</a></li></ul><script>alert(1)</script><table><tr><td>Name</td></tr></table>');
  expect(md).toContain("# Notes");
  expect(md).toContain("- [Next](<a.md>)");
  expect(md).toContain("| Name |");
  expect(md).not.toContain("alert");
});

it("merges selected files in order and refuses truncated input", async () => {
  vi.mocked(viewerReadText).mockImplementation(async path => ({
    content: path === "a.txt" ? "plain" : "<p><strong>rich</strong></p>", truncated: path === "large.md",
  } as Awaited<ReturnType<typeof viewerReadText>>));
  expect(await importMarkdown(["a.txt", "b.html"])).toBe("## a.txt\n\nplain\n\n---\n\n## b.html\n\n**rich**");
  await expect(importMarkdown(["a.txt", "large.md"])).rejects.toThrow("large.md");
});
