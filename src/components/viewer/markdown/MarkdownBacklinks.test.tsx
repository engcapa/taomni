import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MarkdownBacklinks } from "./MarkdownBacklinks";
import { MarkdownPreview } from "../../editor/workspace/MarkdownPreview";
import { indexMarkdown } from "../../../lib/markdownIndex";
import type { OpenFileState } from "../../editor/workspace/codeWorkspaceModel";

vi.mock("../../../lib/markdownIndex", async (original) => {
  const actual = await original<typeof import("../../../lib/markdownIndex")>();
  return {
    ...actual,
    indexMarkdown: vi.fn(),
  };
});

vi.mock("../../editor/workspace/model/mermaid", () => ({ renderMermaid: vi.fn() }));

describe("MarkdownBacklinks and MarkdownPreview backlink alignment", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  afterEach(() => {
    vi.useRealTimers();
    cleanup();
  });

  it("shows identical counts in MarkdownPreview and MarkdownBacklinks without 5s background polling", async () => {
    const incoming = new Map([
      [
        "/repo/docs/b.md",
        [{ path: "/repo/docs/a.md", lineNumber: 3, lineText: "[B](b.md)", target: "/repo/docs/b.md" }],
      ],
    ]);
    vi.mocked(indexMarkdown).mockResolvedValue({
      incoming,
      broken: [],
      unchecked: [],
      unscannedDirs: [],
      partial: false,
      truncated: false,
    });

    const onBacklink = vi.fn();
    const previewFile = {
      key: "root:r1:docs/b.md",
      ref: { kind: "root", rootId: "r1", path: "docs/b.md" },
      title: "b.md",
      text: "# B",
      savedText: "# B",
      loading: false,
    } as unknown as OpenFileState;

    const previewView = render(
      <MarkdownPreview
        workspaceId="ws-1"
        rootPath="/repo"
        file={previewFile}
        onOpenHref={() => false}
        onBacklink={onBacklink}
      />,
    );

    fireEvent.click(screen.getByTestId("markdown-backlinks"));
    await waitFor(() => expect(screen.getByTestId("markdown-backlinks")).toHaveTextContent("(1)"));
    expect(indexMarkdown).toHaveBeenCalledTimes(1);

    // Click the backlink item and verify relative navigation & line number.
    fireEvent.click(screen.getByText(/\/repo\/docs\/a\.md · 3/));
    expect(onBacklink).toHaveBeenCalledWith("a.md", 3);

    // Ensure closing aborts cleanly and opening across >15s triggers zero background rescans.
    previewView.unmount();

    vi.useFakeTimers();
    vi.mocked(indexMarkdown).mockClear();
    const nav = vi.fn();
    const backlinksView = render(
      <MarkdownBacklinks root="/repo" path="/repo/docs/b.md" navigate={nav} />,
    );
    fireEvent.click(screen.getByTestId("markdown-backlinks"));
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    expect(screen.getByTestId("markdown-backlinks")).toHaveTextContent("(1)");
    expect(indexMarkdown).toHaveBeenCalledTimes(1);

    await act(async () => {
      vi.advanceTimersByTime(16_000);
      await Promise.resolve();
    });
    expect(indexMarkdown).toHaveBeenCalledTimes(1);
    backlinksView.unmount();
  });

  it("aborts in-flight scan when backlinks panel closes", async () => {
    let observedSignal: AbortSignal | undefined;
    vi.mocked(indexMarkdown).mockImplementation((_root, _cache, signal) => {
      observedSignal = signal;
      return new Promise(() => undefined);
    });
    render(<MarkdownBacklinks root="/repo" path="/repo/docs/b.md" navigate={vi.fn()} />);
    fireEvent.click(screen.getByTestId("markdown-backlinks"));
    expect(observedSignal?.aborted).toBe(false);
    fireEvent.click(screen.getByTestId("markdown-backlinks"));
    expect(observedSignal?.aborted).toBe(true);
  });
});
