import { observeCoreLinkActions } from "../../../test/coreLinkActions";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { MarkdownPreview } from "./MarkdownPreview";
import { WorkspaceActionHost } from "./workspaceActionHost";
import type { OpenFileState } from "./codeWorkspaceModel";
import { resetWebLinkState } from "../../../lib/webLinks/openWebLink";

const calls = vi.hoisted(() => ({ render: vi.fn() }));
let links: ReturnType<typeof observeCoreLinkActions>;
vi.mock("./model/mermaid", () => ({ renderMermaid: calls.render }));

vi.mock("./codeWorkspaceModel", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./codeWorkspaceModel")>()),
  hashString: (value: string) => value.length,
  errorMessage: String,
  exportMermaidPng: vi.fn(),
  exportMermaidSvg: vi.fn(),
}));

beforeEach(() => {
  resetWebLinkState();
  links = observeCoreLinkActions();
});

afterEach(() => {
  vi.restoreAllMocks();
  cleanup();
  resetWebLinkState();
  delete document.documentElement.dataset.appTheme;
  vi.clearAllMocks();
});

it("keeps search marks, scroll and the completed diagram while changing only preview appearance", async () => {
  document.documentElement.dataset.appTheme = "light";
  let finish!: (value: { svg: string }) => void;
  calls.render.mockResolvedValueOnce({ svg: '<svg data-theme="light"><text>Diagram</text></svg>' })
    .mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const file = { key: "note.md", title: "note.md", text: "# Needle\n\nNeedle text\n\n```mermaid\nflowchart LR\nA-->B\n```" } as OpenFileState;
  const host = new WorkspaceActionHost({ workspaceId: "preview-appearance",
    getDefaultContext: () => ({ focus: "editor", hasActiveFile: true, editorViewId: "primary" }) });
  render(<MarkdownPreview file={file} onOpenHref={() => false} searchOwner={{ actionHost: host, groupId: "primary", standalone: true }} />);
  const root = screen.getByTestId("code-workspace-markdown-preview");
  await waitFor(() => expect(root.querySelector('svg[data-theme="light"]')).not.toBeNull());
  await act(async () => { await host.execute("editor.find"); });
  fireEvent.change(await screen.findByRole("searchbox"), { target: { value: "needle" } });
  expect(screen.getByTestId("markdown-search-count")).toHaveTextContent("1/2");
  const marks = screen.getAllByTestId("markdown-search-match");
  root.scrollTop = 90;
  fireEvent.click(screen.getByTestId("markdown-preview-appearance"));
  fireEvent.click(screen.getByRole("option", { name: "Dark" }));
  expect(calls.render).toHaveBeenLastCalledWith(expect.any(String), expect.any(String), "dark");
  expect(root.querySelector('svg[data-theme="light"]')).not.toBeNull();
  expect(root.scrollTop).toBe(90);
  await act(async () => { finish({ svg: '<svg data-theme="dark"><text>Diagram</text></svg>' }); });
  expect(root.querySelector('svg[data-theme="dark"]')).not.toBeNull();
  expect(screen.getAllByTestId("markdown-search-match")).toEqual(marks);
  expect(screen.getByTestId("markdown-search-count")).toHaveTextContent("1/2");
  expect(root.scrollTop).toBe(90);
  expect(document.documentElement.dataset.appTheme).toBe("light");
  host.dispose();
});

it("offers the shared web link menu for preview anchors and dispatches the chosen target", async () => {
  const file = { key: "links.md", title: "links.md", text: "[Documentation](https://example.test/docs?q=1)" } as OpenFileState;
  render(<MarkdownPreview file={file} onOpenHref={() => false} />);
  const anchor = await screen.findByRole("link", { name: "Documentation" });
  fireEvent.contextMenu(anchor);
  const internal = await screen.findByTestId("context-menu-item-web-open-internal");
  expect(internal).toHaveAttribute("aria-checked", "false");
  fireEvent.click(internal);
  const href = "https://example.test/docs?q=1";
  await waitFor(() => expect(links.review).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    href, pluginUnavailable: true,
  })));
  expect(links.prepare).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    requestId: expect.stringMatching(/^web-link-/), source: "markdown", target: "plugin", href,
  }));
  await waitFor(() => expect(links.decide).toHaveBeenCalledExactlyOnceWith(expect.any(String), "cancel"));
  expect(links.system).not.toHaveBeenCalled();
  expect(links.direct).not.toHaveBeenCalled();

  fireEvent.contextMenu(screen.getByRole("link", { name: "Documentation" }));
  const system = await screen.findByTestId("context-menu-item-web-open-system");
  expect(system).toHaveAttribute("aria-checked", "false");
  fireEvent.click(system);
  await waitFor(() => expect(links.system).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({
    requestId: expect.stringMatching(/^web-link-/), source: "markdown", target: "system", href,
  })));
  expect(links.prepare).toHaveBeenCalledTimes(2);
  expect(links.prepare.mock.calls[0][0].requestId).not.toBe(links.prepare.mock.calls[1][0].requestId);
  expect(links.review).toHaveBeenCalledTimes(1);
  expect(links.direct).not.toHaveBeenCalled();
});
