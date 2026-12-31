import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { localHtmlTransport, type LocalHtmlPreview, type LocalHtmlTransport } from "../../../lib/ipc/localHtml";
import { LocalHtmlOwner, orderedHtmlReferences } from "../../../lib/openFile/localHtmlOwner";
import { resetLocalHtmlTransferStateForTests } from "../../../lib/openFile/localHtmlTransferState";
import { abortHtmlPrompt } from "../../../lib/openFile/localHtmlClosePrompt";
import { useDocumentStore } from "../../../stores/documentStore";
import { HtmlCloseDialog } from "./HtmlCloseDialog";
import { OfflineHtmlWorkspace } from "./OfflineHtmlWorkspace";
import { htmlPreviewCommands } from "../../../lib/openFile/htmlPreviewCommands";

const mock = vi.hoisted(() => ({
  native: true,
  writeText: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("../../../lib/runtime", async importOriginal => ({
  ...await importOriginal<typeof import("../../../lib/runtime")>(),
  getAppPlatform: () => "windows",
  isTauriRuntime: () => mock.native,
}));
vi.mock("../../../lib/clipboard", () => ({ writeText: mock.writeText }));
vi.mock("../../../lib/openFile", () => ({ openFile: vi.fn() }));
vi.mock("../../../lib/webLinks/openWebLink", () => ({ openWebLink: vi.fn() }));
vi.mock("../../../lib/explorer/openExplorer", () => ({ openExplorer: vi.fn() }));
vi.mock("../../../lib/openFile/offlineHtml", () => ({ offlineHtml: null }));

const initial = useDocumentStore.getState();
const file = (id: string, generation = 1): LocalHtmlPreview => ({
  id, generation, name: id + ".html", path: "/docs/" + id + ".html", source: "local",
  token: "local-" + id + generation, readOnlyReason: null, allowScripts: false,
  url: "http://taomni-preview.localhost/local-" + id + generation + "/" + id + ".html",
});
const child = "html-preview-" + "a".repeat(32);
const tabs = () => screen.getAllByRole("tab");
const rows = () => screen.getAllByTestId("html-document-tab");
const active = () => screen.getByRole("tab", { selected: true });

async function setup(ids: string[], detached = false) {
  const documents = ids.map(id => file(id));
  const close = vi.fn<LocalHtmlTransport["close"]>().mockResolvedValue(undefined);
  const closeMany = vi.fn<LocalHtmlTransport["closeMany"]>().mockResolvedValue(undefined);
  const detach = vi.fn<LocalHtmlTransport["detach"]>().mockResolvedValue(undefined);
  const returnToMain = vi.fn<LocalHtmlTransport["returnToMain"]>().mockResolvedValue(undefined);
  const reopen = vi.fn<LocalHtmlTransport["reopen"]>().mockResolvedValue(file(ids[0], 2));
  const onEmpty = vi.fn();
  const owner = new LocalHtmlOwner({
    ...localHtmlTransport,
    close, closeMany, detach, reopen, returnToMain, pending: async () => [],
    attach: async () => ({ label: detached ? child : "main", instance: "current" }),
    snapshot: async () => documents,
    receiveDetach: async () => ({
      documents: documents.map(({ id, generation, name, path, source, readOnlyReason }) =>
        ({ id, generation, name, path, source, readOnlyReason })),
      activeId: ids[0],
    }),
  });
  if (detached) await owner.receiveDetach(child);
  else await owner.synchronize();
  const view = render(<>
    <OfflineHtmlWorkspace owner={owner} detached={detached} onEmpty={onEmpty} />
    <HtmlCloseDialog />
  </>);
  return { owner, close, closeMany, detach, reopen, returnToMain, onEmpty, view };
}

beforeEach(() => {
  setLocale("en");
  vi.clearAllMocks();
  mock.native = true;
  useDocumentStore.setState({
    documents: {}, open: vi.fn().mockResolvedValue(undefined),
    checkExternal: vi.fn().mockResolvedValue(undefined),
  });
});

afterEach(() => {
  cleanup();
  abortHtmlPrompt();
  resetLocalHtmlTransferStateForTests();
  useDocumentStore.setState(initial, true);
});

describe("standalone HTML document tabs", () => {
  it.each(["en", "zh-CN"] as const)("localizes a moved Mail reference and the reopened read-only source in %s", async locale => {
    setLocale(locale);
    const report = { ...file("report"), source: "mail-attachment" as const, readOnlyReason: "mail-attachment" };
    const { id, name, path, source, readOnlyReason, generation } = report;
    const reopen = vi.fn<LocalHtmlTransport["reopen"]>().mockResolvedValue({
      ...file(id, 2), source, readOnlyReason,
    });
    const owner = new LocalHtmlOwner({
      ...localHtmlTransport, reopen,
      attach: async () => ({ label: child, instance: "receiver" }),
      receiveDetach: async () => ({
        activeId: id, documents: [{ id, name, path, source, readOnlyReason, generation }],
      }),
    });
    await owner.receiveDetach(child);
    render(<OfflineHtmlWorkspace owner={owner} detached />);
    const reason = locale === "en" ? "Mail attachment" : "邮件附件";
    expect(screen.getByTestId("html-needs-open")).toHaveTextContent(reason);
    expect(screen.getByTestId("html-needs-open")).not.toHaveTextContent("mail-attachment");
    expect(reopen).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("html-needs-open-open"));
    expect(await screen.findByTestId("html-readonly-reason")).toHaveTextContent(reason);
    expect(screen.getByTestId("html-readonly-reason")).not.toHaveTextContent("mail-attachment");
    expect(reopen).toHaveBeenCalledOnce();
    expect(owner.getSnapshot().documents[0].allowScripts).toBe(false);
  });

  it("binds menu operations to the visible document revision and retires them on unmount", async () => {
    const { close, view } = await setup(["a", "b", "c"]);
    const old = htmlPreviewCommands()!;
    act(() => old.select(-1));
    expect(active()).toHaveTextContent("c.html");
    act(() => old.close());
    expect(close).not.toHaveBeenCalled();
    act(() => htmlPreviewCommands()!.close());
    await waitFor(() => expect(tabs()).toHaveLength(2));
    expect(active()).toHaveTextContent("b.html");
    view.unmount();
    expect(htmlPreviewCommands()).toBeUndefined();
    await setup(["x"], true);
    expect(htmlPreviewCommands()).toBeUndefined();
  });

  it("cycles tabs with the keyboard, skips IME and closes only the active document", async () => {
    const { close, onEmpty } = await setup(["a", "b", "c"]);
    expect(active()).toHaveTextContent("a.html");
    expect(active()).toHaveAttribute("aria-controls", screen.getByRole("tabpanel").id);
    fireEvent.keyDown(active(), { key: "End" });
    expect(active()).toHaveTextContent("c.html");
    expect(active()).toHaveFocus();
    fireEvent.keyDown(active(), { key: "ArrowRight" });
    expect(active()).toHaveTextContent("a.html");
    fireEvent.keyDown(active(), { key: "Tab", ctrlKey: true, shiftKey: true });
    expect(active()).toHaveTextContent("c.html");
    fireEvent.keyDown(active(), { key: "Tab", ctrlKey: true });
    expect(active()).toHaveTextContent("a.html");
    for (const extra of [{ keyCode: 229 }, { isComposing: true }, { repeat: true }, { altKey: true }, { shiftKey: true }]) {
      fireEvent.keyDown(active(), { key: "w", ctrlKey: true, ...extra });
    }
    fireEvent.keyDown(active(), { key: "ArrowRight", isComposing: true });
    expect(close).not.toHaveBeenCalled();
    expect(active()).toHaveTextContent("a.html");
    fireEvent.keyDown(active(), { key: "w", ctrlKey: true });
    await waitFor(() => expect(tabs()).toHaveLength(2));
    expect(close).toHaveBeenCalledExactlyOnceWith(expect.anything(), file("a"));
    expect(active()).toHaveTextContent("b.html");
    expect(onEmpty).not.toHaveBeenCalled();
  });

  it("routes the main menu close to the current document once and ignores it in a child", async () => {
    const main = await setup(["a", "b"]);
    fireEvent.click(tabs()[1]);
    act(() => { htmlPreviewCommands()!.close(); });
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(main.close).toHaveBeenCalledExactlyOnceWith(expect.anything(), file("b"));
    expect(active()).toHaveTextContent("a.html");
    main.view.unmount();
    const child = await setup(["c"], true);
    expect(htmlPreviewCommands()).toBeUndefined();
    act(() => { htmlPreviewCommands()?.close(); });
    expect(child.close).not.toHaveBeenCalled();
    expect(active()).toHaveTextContent("c.html");
  });

  it("provides a keyboard menu, returns focus and acts on the original inactive row", async () => {
    const { closeMany } = await setup(["a", "b", "c"]);
    active().focus();
    fireEvent.keyDown(active(), { key: "F10", shiftKey: true });
    expect(await screen.findByRole("menu")).toBeInTheDocument();
    fireEvent.keyDown(window, { key: "Tab", ctrlKey: true });
    expect(active()).toHaveTextContent("a.html");
    fireEvent.keyDown(window, { key: "Escape" });
    expect(active()).toHaveFocus();
    fireEvent.contextMenu(rows()[1]);
    fireEvent.click(screen.getByTestId("html-tab-menu-copy-path"));
    await waitFor(() => expect(mock.writeText).toHaveBeenCalledExactlyOnceWith("/docs/b.html"));
    expect(active()).toHaveTextContent("a.html");
    fireEvent.contextMenu(rows()[1]);
    fireEvent.click(screen.getByTestId("html-tab-menu-close-others"));
    await waitFor(() => expect(tabs()).toHaveLength(1));
    expect(closeMany).toHaveBeenCalledExactlyOnceWith(expect.anything(), [file("a"), file("c")]);
    expect(active()).toHaveTextContent("b.html");
  });

  it("keeps the current document on a cancelled dirty close and restores keyboard focus", async () => {
    const { close } = await setup(["a"]);
    act(() => { useDocumentStore.getState().createUntitled("/docs/a.html", { content: "draft", dirty: true }); });
    const button = screen.getByTestId("html-document-close");
    button.focus();
    fireEvent.click(button);
    const cancel = await screen.findByTestId("browser-close-cancel");
    await waitFor(() => expect(cancel).toHaveFocus());
    expect(button).toBeDisabled();
    fireEvent.keyDown(cancel, { key: "Escape", isComposing: true });
    expect(screen.getByTestId("browser-close-dialog")).toBeInTheDocument();
    fireEvent.keyDown(cancel, { key: "Escape" });
    await waitFor(() => expect(button).toBeEnabled());
    expect(close).not.toHaveBeenCalled();
    expect(rows()[0]).toHaveAttribute("data-dirty", "true");
    await waitFor(() => expect(button).toHaveFocus());
  });

  it("does not accept external drags and preserves the active document during a local reorder", async () => {
    const { owner, detach } = await setup(["a", "b", "c"]);
    const dataTransfer = { setData: vi.fn(), dropEffect: "none" };
    const order = () => orderedHtmlReferences(owner.getSnapshot()).map(item => item.id);
    fireEvent.dragOver(rows()[1], { dataTransfer });
    fireEvent.drop(rows()[1], { dataTransfer });
    expect(order()).toEqual(["a", "b", "c"]);
    fireEvent.dragStart(rows()[2], { dataTransfer });
    expect(dataTransfer.setData).toHaveBeenCalledWith("application/x-taomni-html-document", "c");
    fireEvent.dragOver(rows()[0], { dataTransfer, clientX: -10 });
    expect(rows()[0]).toHaveAttribute("data-drop-side", "before");
    fireEvent.drop(rows()[0], { dataTransfer });
    expect(order()).toEqual(["c", "a", "b"]);
    expect(active()).toHaveTextContent("a.html");
    expect(detach).not.toHaveBeenCalled();
    fireEvent.contextMenu(rows()[0]);
    fireEvent.click(screen.getByTestId("html-tab-menu-close-right"));
    await waitFor(() => expect(order()).toEqual(["c"]));
  });

  it("rolls back a rejected move and disables transfer actions in browser mode", async () => {
    const { detach, view } = await setup(["a"]);
    detach.mockRejectedValueOnce({ code: "UNAVAILABLE" });
    fireEvent.click(screen.getByTestId("html-detach-group"));
    expect(await screen.findByTestId("html-document-error")).toHaveAttribute("role", "alert");
    expect(active()).toHaveTextContent("a.html");
    expect(screen.getByTestId("html-frame")).toBeInTheDocument();
    view.unmount();
    mock.native = false;
    await setup(["b"]);
    expect(screen.queryByTestId("html-detach-group")).toBeNull();
    fireEvent.contextMenu(rows()[0]);
    expect(screen.queryByTestId("html-tab-menu-detach")).toBeNull();
  });

  it("returns every document to main or retains the same pending group for retry", async () => {
    const { returnToMain, onEmpty, owner, closeMany, reopen, detach } = await setup(["a", "b"], true);
    const button = screen.getByRole("button", { name: "Move all previews back to the main window" });
    const before = owner.getSnapshot();
    returnToMain.mockRejectedValueOnce({ code: "STALE_OWNER", detailId: "transfer-cancelled" });
    fireEvent.click(button);
    expect(await screen.findByTestId("html-document-error")).toBeVisible();
    expect(owner.getSnapshot()).toBe(before);
    expect(onEmpty).not.toHaveBeenCalled();
    expect(button).toBeEnabled();
    fireEvent.click(button);
    await waitFor(() => expect(onEmpty).toHaveBeenCalledTimes(1));
    expect(returnToMain).toHaveBeenLastCalledWith({ label: child, instance: "current" }, before.pending, "a");
    expect(closeMany).not.toHaveBeenCalled();
    expect(detach).not.toHaveBeenCalled();
    expect(reopen).not.toHaveBeenCalled();
  });

  it("retains unsaved changes on a cancelled return and focuses the original button", async () => {
    const { returnToMain, onEmpty } = await setup(["a"], true);
    fireEvent.click(screen.getByTestId("html-needs-open-open"));
    await screen.findByTestId("html-frame");
    act(() => { useDocumentStore.getState().createUntitled("/docs/a.html", { content: "draft", dirty: true }); });
    const button = screen.getByTestId("html-return-to-main");
    button.focus();
    fireEvent.click(button);
    const cancel = await screen.findByTestId("browser-close-cancel");
    expect(button).toBeDisabled();
    expect(screen.getByTestId("browser-close-meta")).toHaveAttribute("data-intent", "transfer");
    fireEvent.click(cancel);
    await waitFor(() => expect(button).toHaveFocus());
    expect(rows()[0]).toHaveAttribute("data-dirty", "true");
    expect(returnToMain).not.toHaveBeenCalled();
    expect(onEmpty).not.toHaveBeenCalled();
  });

  it.each([false, true])("returns keyboard focus on the enable commit without waiting for a frame, moved=%s", async moved => {
    const { returnToMain } = await setup(["a"], true);
    fireEvent.click(screen.getByTestId("html-needs-open-open"));
    await screen.findByTestId("html-frame");
    act(() => { useDocumentStore.getState().createUntitled("/docs/a.html", { content: "draft", dirty: true }); });
    const button = screen.getByTestId("html-return-to-main");
    button.focus();
    fireEvent.click(button);
    const cancel = await screen.findByTestId("browser-close-cancel");
    expect(button).toBeDisabled();
    const other = document.createElement("button");
    document.body.append(other);
    const frame = vi.spyOn(window, "requestAnimationFrame").mockImplementation(() => 1);
    try {
      fireEvent.click(cancel);
      if (moved) other.focus();
      await waitFor(() => expect(button).toBeEnabled());
      expect(screen.queryByTestId("browser-close-dialog")).toBeNull();
      expect(moved ? other : button).toHaveFocus();
      expect(rows()[0]).toHaveAttribute("data-dirty", "true");
      expect(returnToMain).not.toHaveBeenCalled();
    } finally {
      frame.mockRestore();
      other.remove();
    }
  });

  it("keeps transferred references inert, handles a refused reopen, and retries the exact version", async () => {
    const { reopen, onEmpty } = await setup(["a"], true);
    expect(screen.queryByTestId("html-frame")).toBeNull();
    expect(screen.queryByTestId("html-detach-group")).toBeNull();
    expect(screen.getByTestId("html-needs-open-path")).toHaveTextContent("/docs/a.html");
    expect(reopen).not.toHaveBeenCalled();
    reopen.mockRejectedValueOnce({ code: "SOURCE_CHANGED" });
    fireEvent.click(screen.getByTestId("html-needs-open-open"));
    expect(await screen.findByTestId("html-document-error")).toBeInTheDocument();
    expect(screen.queryByTestId("html-frame")).toBeNull();
    fireEvent.click(screen.getByTestId("html-needs-open-open"));
    expect(await screen.findByTestId("html-frame")).toHaveAttribute("sandbox", "allow-scripts");
    expect(reopen).toHaveBeenCalledTimes(2);
    expect(reopen.mock.calls[1][1]).toEqual(reopen.mock.calls[0][1]);
    expect(reopen.mock.calls[1][2]).not.toEqual(reopen.mock.calls[0][2]);
    expect(screen.queryByTestId("html-document-error")).toBeNull();
    expect(screen.queryByTestId("html-network-allow")).toBeNull();
    expect(screen.getByTestId("html-network-banner")).toHaveTextContent("Page scripts are disabled");
    fireEvent.click(screen.getByTestId("html-document-close"));
    await waitFor(() => expect(onEmpty).toHaveBeenCalledTimes(1));
  });
});
