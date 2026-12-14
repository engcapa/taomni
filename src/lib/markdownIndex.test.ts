import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { indexMarkdown, noteParser, references } from "./markdownIndex";
import { sftpListLocalDetailed } from "./sftp";
import { viewerReadText } from "./viewer";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("./sftp", () => ({ sftpListLocalDetailed: vi.fn() }));
vi.mock("./viewer", () => ({ viewerReadText: vi.fn() }));
vi.mock("../stores/documentStore", () => ({ useDocumentStore: { getState: () => ({ documents: {} }) } }));

describe("markdownIndex", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // Default to IPC unavailable so fallback tests exercise the sftp/viewer walker unless native scan is mocked.
    vi.mocked(invoke).mockRejectedValue(new Error("__TAURI_INTERNALS__ unavailable"));
  });

  it("parses wiki headings, aliases and reference-style links while skipping fenced and inline code", () => {
    const text = "Read [[other note#Heading|here]]\n\n[ref][id]\n\n[id]: other.md\n\n`[[skip]]`\n\n~~~\n[[skip]]\n~~~";
    expect(noteParser.parse(text)).toContain('href="other%20note.md#Heading">here</a>');
    expect(references("/d/start.md", text).map((item) => [item.lineNumber, item.target]))
      .toEqual([[1, "/d/other note.md"], [3, "/d/other.md"]]);
  });

  it("rebuilds reverse edges when targets move or disappear even if sources are cached", async () => {
    const cache = new Map();
    const scan = async (...names: string[]) => {
      vi.mocked(sftpListLocalDetailed).mockResolvedValue({
        entries: names.map((name) => ({
          name, path: "/book/" + name, fileType: "file", size: 1, mtime: 2,
        })),
      } as Awaited<ReturnType<typeof sftpListLocalDetailed>>);
      vi.mocked(viewerReadText).mockImplementation(async (path) => ({
        content: path.endsWith("a.md") ? "[[b]] and [b](b.md)" : "",
      } as Awaited<ReturnType<typeof viewerReadText>>));
      return indexMarkdown("/book", cache, new AbortController().signal);
    };
    expect((await scan("a.md", "b.md")).incoming.get("/book/b.md")).toHaveLength(2);
    expect((await scan("a.md", "c.md")).broken).toHaveLength(2);
    expect((await scan("a.md")).broken[0].path).toBe("/book/a.md");
    expect((await scan("b.md")).incoming.size).toBe(0);
  });

  it("uses native bounded scan, keeps unscanned directory targets unchecked instead of broken, and applies unsaved overlays", async () => {
    const cache = new Map();
    vi.mocked(invoke).mockResolvedValueOnce({
      root: "/repo",
      files: [
        {
          path: "/repo/a.md",
          stamp: "10:40",
          size: 40,
          content: "See [B](b.mdown), [Locked](locked/secret.md), and [Gone](missing.md).",
          truncated: false,
        },
        {
          path: "/repo/b.mdown",
          stamp: "10:12",
          size: 12,
          content: "# B",
          truncated: false,
        },
      ],
      unscannedDirs: ["/repo/locked"],
      partial: true,
      truncated: false,
      cancelled: false,
    });

    const first = await indexMarkdown("/repo", cache, new AbortController().signal);
    expect(first.incoming.get("/repo/b.mdown")).toHaveLength(1);
    expect(first.broken.map((item) => item.target)).toEqual(["/repo/missing.md"]);
    expect(first.unchecked.map((item) => item.target)).toEqual(["/repo/locked/secret.md"]);
    expect(first.partial).toBe(true);

    // Second scan returns cached null content and overlays unsaved edit adding a second ref to b.mdown.
    vi.mocked(invoke).mockResolvedValueOnce({
      root: "/repo",
      files: [
        { path: "/repo/a.md", stamp: "10:40", size: 40, content: null, truncated: false },
        { path: "/repo/b.mdown", stamp: "10:12", size: 12, content: null, truncated: false },
      ],
      unscannedDirs: [],
      partial: false,
      truncated: false,
      cancelled: false,
    });
    const second = await indexMarkdown("/repo", cache, new AbortController().signal, {
      getUnsavedContent: (key) => (key === "/repo/a.md" ? "[B1](b.mdown)\n[B2](b.mdown)" : undefined),
    });
    expect(second.incoming.get("/repo/b.mdown")).toHaveLength(2);
    expect(second.broken).toHaveLength(0);
  });

  it("forwards abort signal to workspace_search_cancel", async () => {
    const controller = new AbortController();
    vi.mocked(invoke).mockImplementation((cmd) => {
      if (cmd === "workspace_markdown_index_scan") {
        return new Promise((_resolve, reject) => {
          controller.signal.addEventListener("abort", () => reject(new DOMException("aborted", "AbortError")));
        });
      }
      return Promise.resolve(true);
    });
    const pending = indexMarkdown("/repo", new Map(), controller.signal);
    controller.abort();
    await expect(pending).rejects.toThrow(/aborted/i);
    expect(invoke).toHaveBeenCalledWith("workspace_search_cancel", expect.objectContaining({ searchId: expect.any(String) }));
  });
});
