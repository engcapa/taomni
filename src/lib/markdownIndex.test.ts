import { expect, it, vi } from "vitest";
import { indexMarkdown, noteParser, references } from "./markdownIndex";
import { sftpListLocalDetailed } from "./sftp";
import { viewerReadText } from "./viewer";

vi.mock("./sftp", () => ({ sftpListLocalDetailed: vi.fn() }));
vi.mock("./viewer", () => ({ viewerReadText: vi.fn() }));
vi.mock("../stores/documentStore", () => ({ useDocumentStore: { getState: () => ({ documents: {} }) } }));

it("parses wiki headings, aliases and reference-style links while skipping fenced and inline code", () => {
  const text = "Read [[other note#Heading|here]]\n\n[ref][id]\n\n[id]: other.md\n\n`[[skip]]`\n\n~~~\n[[skip]]\n~~~";
  expect(noteParser.parse(text)).toContain('href="other%20note.md#Heading">here</a>');
  expect(references("/d/start.md", text).map(item => [item.lineNumber, item.target]))
    .toEqual([[1, "/d/other note.md"], [3, "/d/other.md"]]);
});

it("rebuilds reverse edges when targets move or disappear even if sources are cached", async () => {
  const cache = new Map();
  const scan = async (...names: string[]) => {
    vi.mocked(sftpListLocalDetailed).mockResolvedValue({ entries: names.map(name => ({
      name, path: "/book/" + name, fileType: "file", size: 1, mtime: 2,
    })) } as Awaited<ReturnType<typeof sftpListLocalDetailed>>);
    vi.mocked(viewerReadText).mockImplementation(async path => ({
      content: path.endsWith("a.md") ? "[[b]] and [b](b.md)" : "",
    } as Awaited<ReturnType<typeof viewerReadText>>));
    return indexMarkdown("/book", cache, new AbortController().signal);
  };
  expect((await scan("a.md", "b.md")).incoming.get("/book/b.md")).toHaveLength(2);
  expect((await scan("a.md", "c.md")).broken).toHaveLength(2);
  expect((await scan("a.md")).broken[0].path).toBe("/book/a.md");
  expect((await scan("b.md")).incoming.size).toBe(0);
});
