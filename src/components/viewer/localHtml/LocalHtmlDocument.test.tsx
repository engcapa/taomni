import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ComponentProps } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { zoomFromMenu } from "../../../lib/pageZoom";
import { loadLocalHtmlUiState, resetLocalHtmlTabUiState } from "../../../lib/openFile/localHtmlTransferState";
import { LocalHtmlDocument } from "./LocalHtmlDocument";

const state = vi.hoisted(() => ({
  doc: { key: "/docs/main.html", path: "/docs/main.html", content: "<h1>Test</h1>", readOnly: false },
  open: vi.fn(), save: vi.fn(), checkExternal: vi.fn(), holdEditor: vi.fn(), releaseEditor: vi.fn(),
}));

vi.mock("../../../stores/documentStore", () => {
  const getState = () => ({ ...state, documents: { [state.doc.key]: state.doc } });
  return { useDocumentStore: Object.assign((selector: (store: ReturnType<typeof getState>) => unknown) =>
    selector(getState()), { getState }) };
});
vi.mock("../../../lib/openFile", () => ({ openFile: vi.fn() }));
vi.mock("../../../lib/explorer/openExplorer", () => ({ openExplorer: vi.fn() }));

function properties() {
  return {
    id: "standalone", generation: 1, path: state.doc.path, source: "local", active: true,
    allowScripts: false, preview: { url: "http://taomni-preview.localhost/first/main.html", token: "first" },
    links: {
      openWebLink: vi.fn(async () => ({ ok: true as const })),
    },
    reload: vi.fn(async () => undefined),
    describeFailure: () => ({ message: "Refresh failed", retryable: true }),
  } satisfies ComponentProps<typeof LocalHtmlDocument>;
}

function sendExternal(frame: HTMLIFrameElement, token = "first") {
  act(() => {
    window.dispatchEvent(new MessageEvent("message", {
      source: frame.contentWindow,
      data: { type: "taomni-html-preview", kind: "external", token, href: "https://pages.example/report" },
    }));
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  state.save.mockResolvedValue(undefined);
  state.holdEditor.mockReturnValue(state.releaseEditor);
  setLocale("en");
  resetLocalHtmlTabUiState();
});
afterEach(() => {
  cleanup();
  resetLocalHtmlTabUiState();
});

describe("Core HTML document without a browser tab", () => {
  it("registers one foreground zoom target and retires it during transfer and on unmount", () => {
    const props = properties();
    const view = render(<LocalHtmlDocument {...props} />);
    const panel = screen.getByTestId("html-preview");
    vi.spyOn(panel, "getClientRects").mockReturnValue([new DOMRect(0, 0, 640, 480)] as unknown as DOMRectList);
    const zoom = screen.getByTestId("html-zoom");
    expect(zoom).toHaveValue("100");
    act(() => { expect(zoomFromMenu("in")).toBe(true); });
    expect(zoom).toHaveValue("110");
    fireEvent.keyDown(panel, { ctrlKey: true, key: "=", isComposing: true });
    expect(zoom).toHaveValue("110");
    fireEvent.keyDown(panel, { ctrlKey: true, key: "-" });
    expect(zoom).toHaveValue("100");
    view.rerender(<LocalHtmlDocument {...props} transferLocked />);
    expect(zoomFromMenu("in")).toBe(false);
    view.rerender(<LocalHtmlDocument {...props} />);
    act(() => { expect(zoomFromMenu("out")).toBe(true); });
    expect(zoom).toHaveValue("90");
    act(() => { expect(zoomFromMenu("reset")).toBe(true); });
    expect(zoom).toHaveValue("100");
    view.unmount();
    expect(zoomFromMenu("in")).toBe(false);
  });

  it.each([
    ["local", "associated", "this document and its declared local assets"],
    ["workspace", "associated", "this document and its declared local assets"],
    ["remote-temp", "single", "this temporary copy only"],
    ["mail-attachment", "single", "this temporary copy only"],
  ])("states the actual %s access boundary without folder grants", (source, scope, label) => {
    render(<LocalHtmlDocument {...properties()} source={source} />);
    expect(screen.getByTestId("html-read-access")).toHaveAttribute("data-scope", scope);
    expect(screen.getByTestId("html-read-access")).toHaveTextContent(label);
    expect(screen.queryByTestId("html-project-once")).toBeNull();
    expect(screen.queryByTestId("html-project-remember")).toBeNull();
  });

  it("exposes no network, directory or internal-browser authority", async () => {
    const props = properties();
    render(<LocalHtmlDocument {...props} />);
    const frame = screen.getByTestId("html-frame") as HTMLIFrameElement;
    expect(frame).toHaveAttribute("sandbox", "allow-scripts");
    expect(frame).toHaveAttribute("referrerpolicy", "no-referrer");
    expect(screen.getByTestId("html-network-banner")).toHaveTextContent("Network requests blocked");
    expect(screen.getByTestId("html-network-banner")).toHaveTextContent("Page scripts are disabled");
    expect(screen.queryByTestId("html-network-allow")).toBeNull();
    expect(screen.queryByTestId("html-network-proxy")).toBeNull();
    expect(screen.queryByText(/Choose folder for this preview/)).toBeNull();
    sendExternal(frame);
    expect(await screen.findByTestId("html-external-url")).toHaveTextContent("https://pages.example/report");
    expect(screen.queryByTestId("html-external-target-system")).toBeNull();
    expect(screen.queryByTestId("html-external-target-internal")).toBeNull();
    expect(props.links.openWebLink).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("html-external-open"));
    await waitFor(() => expect(props.links.openWebLink).toHaveBeenCalledTimes(1));
    expect(props.links.openWebLink).toHaveBeenCalledWith(expect.objectContaining({
      href: "https://pages.example/report", target: "system", requestId: expect.any(String),
    }));
  });

  it("retires the dialog and prevents source writes while a transfer owns the document", async () => {
    const props = properties();
    const view = render(<LocalHtmlDocument {...props} />);
    fireEvent.click(screen.getByTestId("html-mode-split"));
    const frame = screen.getByTestId("html-frame") as HTMLIFrameElement;
    sendExternal(frame);
    expect(screen.getByTestId("html-external-dialog")).toBeInTheDocument();
    view.rerender(<LocalHtmlDocument {...props} transferLocked />);
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    expect(state.holdEditor).toHaveBeenCalledWith(state.doc.path);
    expect(state.releaseEditor).not.toHaveBeenCalled();
    sendExternal(frame);
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    const source = screen.getByTestId("viewer-editor-content");
    expect(source).toHaveAttribute("contenteditable", "false");
    fireEvent.keyDown(source, { ctrlKey: true, key: "s" });
    expect(state.save).not.toHaveBeenCalled();
    expect(props.links.openWebLink).not.toHaveBeenCalled();
    view.rerender(<LocalHtmlDocument {...props} />);
    expect(state.releaseEditor).toHaveBeenCalledOnce();
    expect(source).toHaveAttribute("contenteditable", "true");
  });

  it("keeps a temporary source read-only even if the shared editor has writable state", () => {
    const props = properties();
    render(<LocalHtmlDocument {...props} source="remote-temp" readOnlyReason="Read-only copy" />);
    fireEvent.click(screen.getByTestId("html-mode-split"));
    const source = screen.getByTestId("viewer-editor-content");
    expect(source).toHaveAttribute("contenteditable", "false");
    fireEvent.keyDown(source, { ctrlKey: true, key: "s" });
    expect(screen.getByTestId("html-save-refresh")).toBeDisabled();
    expect(state.save).not.toHaveBeenCalled();
    expect(props.reload).not.toHaveBeenCalled();
  });

  it("saves and refreshes exactly once from the actual CodeMirror binding", async () => {
    const props = properties();
    render(<LocalHtmlDocument {...props} />);
    fireEvent.click(screen.getByTestId("html-mode-split"));
    const source = screen.getByTestId("viewer-editor-content");
    fireEvent.keyDown(source, { ctrlKey: true, key: "s", code: "KeyS" });
    await waitFor(() => expect(props.reload).toHaveBeenCalledTimes(1));
    expect(state.save).toHaveBeenCalledTimes(1);
    expect(state.save).toHaveBeenCalledWith(state.doc.path);
  });

  it("skips IME and already handled shortcuts before parent dispatch", () => {
    const props = properties();
    render(<LocalHtmlDocument {...props} />);
    fireEvent.click(screen.getByTestId("html-mode-split"));
    const panel = screen.getByTestId("html-preview");
    fireEvent.keyDown(panel, { key: "s", ctrlKey: true, isComposing: true });
    fireEvent.keyDown(panel, { key: "s", ctrlKey: true, keyCode: 229 });
    const handled = new KeyboardEvent("keydown", { key: "s", ctrlKey: true, bubbles: true, cancelable: true });
    handled.preventDefault();
    fireEvent(panel, handled);
    expect(state.save).not.toHaveBeenCalled();
  });

  it("keeps useful messages across a remount without retaining private preview addresses", () => {
    const props = properties();
    const view = render(<LocalHtmlDocument {...props} />);
    fireEvent.click(screen.getByTestId("html-console-toggle"));
    const frame = screen.getByTestId("html-frame") as HTMLIFrameElement;
    const tell = (kind: string, fields: Record<string, string>) => act(() => {
      window.dispatchEvent(new MessageEvent("message", {
        source: frame.contentWindow,
        data: { type: "taomni-html-preview", token: "first", kind, ...fields },
      }));
    });
    tell("console", { message: "Local sandbox ready" });
    tell("console", { message: "Read " + props.preview.url });
    tell("blocked", { href: props.preview.url, message: "Blocked" });
    tell("external", { href: "https://pages.example/?ref=%2566irst" });
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
    expect(props.links.openWebLink).not.toHaveBeenCalled();
    expect(screen.getByTestId("html-console")).toHaveTextContent("Local sandbox ready");
    const cached = loadLocalHtmlUiState(props.id);
    expect(cached.lastGeneration).toBe(1);
    expect(JSON.stringify(cached)).not.toMatch(/first|taomni-preview|%2566irst/);
    expect(cached.consoleEntries).toHaveLength(4);
    view.unmount();
    const next = render(<LocalHtmlDocument {...props} />);
    expect(screen.getByTestId("html-console")).toHaveTextContent("Local sandbox ready");
    const newer = { token: "second", url: "http://taomni-preview.localhost/second/main.html" };
    next.rerender(<LocalHtmlDocument {...props} generation={2} preview={newer} />);
    expect(loadLocalHtmlUiState(props.id)).toMatchObject({ lastGeneration: 2, consoleEntries: [] });
    expect(screen.getByTestId("html-console")).not.toHaveTextContent("Local sandbox ready");
  });

  it("does not reload a newer generation when an earlier save completes", async () => {
    const props = properties();
    let finish!: () => void;
    state.save.mockReturnValueOnce(new Promise<void>(resolve => { finish = resolve; }));
    const view = render(<LocalHtmlDocument {...props} />);
    fireEvent.click(screen.getByTestId("html-mode-split"));
    fireEvent.keyDown(screen.getByTestId("viewer-editor-content"), { key: "s", ctrlKey: true });
    expect(state.save).toHaveBeenCalledTimes(1);
    const updated = { token: "second", url: "http://taomni-preview.localhost/second/main.html" };
    view.rerender(<LocalHtmlDocument {...props} generation={2} preview={updated} />);
    await act(async () => { finish(); });
    expect(props.reload).not.toHaveBeenCalled();
    const frame = screen.getByTestId("html-frame") as HTMLIFrameElement;
    expect(frame).toHaveAttribute("src", updated.url);
    sendExternal(frame, "first");
    expect(screen.queryByTestId("html-external-dialog")).toBeNull();
  });
});
