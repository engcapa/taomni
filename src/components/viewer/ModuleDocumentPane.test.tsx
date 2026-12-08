import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setLocale } from "../../lib/i18n";
import { deferred, moduleRecord } from "../../lib/tests/pluginFrontendHarness";
import { usePluginFrontendStore } from "../../stores/pluginFrontendStore";
import { readModuleDocument } from "../../lib/openFile/mediaStream";
import { sftpOpenPath } from "../../lib/sftp";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { ModuleDocumentPane, type ModuleDocumentInput } from "./ModuleDocumentPane";
import { ViewerCloseDialog } from "./ViewerDialogs";
import { useExplorerStore } from "../../stores/explorerStore";
import { useDocumentStore } from "../../stores/documentStore";

let attached: ModuleDocumentInput["document"];
let attachedInput: ModuleDocumentInput;
vi.mock("../plugins/PluginTabPane", () => ({
  PluginTabPane: ({ componentProps }: { componentProps: ModuleDocumentInput }) => {
    attachedInput = componentProps;
    attached = componentProps.document;
    return <p>{attached.name}</p>;
  },
}));
vi.mock("../../lib/sftp", async (original) => ({
  ...await original<typeof import("../../lib/sftp")>(), sftpOpenPath: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("../../lib/settingsNavigation", () => ({ openSettingsSection: vi.fn() }));
vi.mock("../../lib/openFile/mediaStream", async (original) => ({
  ...await original<typeof import("../../lib/openFile/mediaStream")>(), readModuleDocument: vi.fn(),
}));

const viewer = { path: "/tmp/ledger.xlsx", kind: "document" as const };
const slug = "taoffice-excel";
function install(lifecycle: "disabled" | "enabled", owner = { slug, name: "Excel", kind: "excel", extension: "xlsx" }) {
  const record = moduleRecord(lifecycle);
  record.slug = owner.slug;
  record.manifest = { ...record.manifest!, slug: owner.slug, id: `taomni-plugin-${owner.slug}`, name: owner.name,
    document: { fileKinds: [owner.kind], extensions: [owner.extension] }, permissions: ["fs.readUserFile"] };
  usePluginFrontendStore.setState({ records: { [owner.slug]: record } });
}

beforeEach(() => {
  setLocale("en");
  vi.clearAllMocks();
  usePluginFrontendStore.setState({ status: "ready", listedSlugs: null, pending: new Set(), records: {}, epochs: {}, attach: () => () => {} });
  useExplorerStore.setState({ tabs: [], activeTabId: null, activeDocumentTabs: {} });
  useDocumentStore.setState({ documents: {}, moduleDrafts: {}, closeRequest: undefined });
});
afterEach(cleanup);

it("waits for this document's module lookup before showing an installation prompt", () => {
  usePluginFrontendStore.setState({ listedSlugs: new Set(["mfa"]) });
  render(<ModuleDocumentPane viewer={viewer} active />);
  expect(screen.getByRole("status")).toHaveTextContent("Checking module status…");
  expect(screen.queryByTestId("document-module-state")).toBeNull();

  act(() => {
    usePluginFrontendStore.setState({ listedSlugs: new Set(["mfa", slug]) });
    install("enabled");
  });
  expect(screen.getByText("ledger.xlsx")).toBeVisible();
  expect(screen.queryByTestId("document-module-state")).toBeNull();
});

it("shows the document owner and lets the user explicitly open the store or system app", async () => {
  render(<ModuleDocumentPane viewer={viewer} active />);
  expect(screen.getByText("Excel is not installed")).toBeVisible();
  expect(readModuleDocument).not.toHaveBeenCalled();
  expect(sftpOpenPath).not.toHaveBeenCalled();
  act(() => install("disabled"));
  expect(screen.getByText("Excel is disabled")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Open module store" }));
  expect(openSettingsSection).toHaveBeenCalledWith("module-store");
  vi.mocked(sftpOpenPath).mockRejectedValueOnce(new Error("no association"));
  fireEvent.click(screen.getByRole("button", { name: "Open in system app" }));
  expect(sftpOpenPath).toHaveBeenCalledWith(viewer.path);
  expect(await screen.findByRole("alert")).toHaveTextContent("no association");
});

it("invalidates pending reads and prevents another read after disable or close", async () => {
  install("enabled");
  const view = render(<ModuleDocumentPane viewer={{ ...viewer, source: "remote-temp" }} active />);
  expect(screen.getByTestId("document-readonly")).toBeVisible();
  expect(attached.readOnly).toBe(true);
  const first = attached;
  const pending = deferred<Blob>();
  vi.mocked(readModuleDocument).mockReturnValueOnce(pending.promise);
  const read = first.read();
  expect(readModuleDocument).toHaveBeenCalledWith(viewer.path, slug, expect.any(String), 128 << 20);
  act(() => install("disabled"));
  pending.resolve(new Blob([Uint8Array.of(42)]));
  await expect(read).rejects.toMatchObject({ name: "AbortError" });
  await expect(first.read()).rejects.toMatchObject({ name: "AbortError" });
  act(() => install("enabled"));
  expect(attached).not.toBe(first);
  view.unmount();
  await expect(attached.read()).rejects.toMatchObject({ name: "AbortError" });
  expect(readModuleDocument).toHaveBeenCalledTimes(1);
});

it("offers conversion destinations only to the authorized writable document", async () => {
  const mediaViewer = { path: "/tmp/recording.avi", kind: "document" as const };
  install("enabled", { slug: "taoffice-video", name: "Media", kind: "video", extension: "avi" });
  const view = render(<ModuleDocumentPane viewer={mediaViewer} active />);
  expect(attached.copyExtensions).toEqual(["mp4", "webm"]);
  const writable = attached;
  const contents = new Uint8Array([42]);
  await expect(writable.saveCopy!(contents, { extension: "svg" })).rejects.toThrow("format is unavailable");

  view.rerender(<ModuleDocumentPane viewer={{ ...mediaViewer, source: "remote-temp" }} active />);
  expect(attached).not.toBe(writable);
  expect(attached.readOnly).toBe(true);
  expect(attached.copyExtensions).toBeUndefined();
  expect(attached.saveCopy).toBeUndefined();
  await expect(writable.saveCopy!(contents, { extension: "mp4" })).rejects.toMatchObject({ name: "AbortError" });
});

it.each([
  { slug: "taoffice-word", name: "Word", kind: "word", extension: "docm" },
  { slug, name: "Excel", kind: "excel", extension: "xlsm" },
])("grants read-only document access for $extension", async (owner) => {
  install("enabled", owner);
  const path = `/tmp/sample.${owner.extension.toUpperCase()}`;
  vi.mocked(readModuleDocument).mockResolvedValueOnce(new Blob([Uint8Array.of(80, 75)]));
  render(<ModuleDocumentPane viewer={{ ...viewer, path }} active />);

  expect(screen.getByRole("status")).toHaveTextContent("Read-only preview for macro-enabled files");
  expect(attached.readOnly).toBe(true);
  expect(attached.saveOriginal).toBeUndefined();
  expect(attached.saveCopy).toBeUndefined();
  expect(attached.trackDraft).toBeUndefined();
  expect(await attached.read()).toHaveProperty("size", 2);
  expect(readModuleDocument).toHaveBeenCalledWith(path, owner.slug, expect.any(String), 128 << 20);
});

it("offers Visio export formats from a writable source and revokes the copy lease for read-only sources", async () => {
  const viewer = { path: "/tmp/plan.vsdx", kind: "document" as const };
  install("enabled", { slug: "taoffice-visio", name: "Visio", kind: "visio", extension: "vsdx" });
  const view = render(<ModuleDocumentPane viewer={viewer} active />);
  expect(attached.copyExtensions).toEqual(["svg", "pdf", "drawio", "vsdx"]);
  const writable = attached;
  const bytes = new Uint8Array([1]);
  await expect(writable.saveCopy!(bytes, { extension: "mp4" })).rejects.toThrow("format is unavailable");
  await expect(writable.saveCopy!(bytes, { extension: "vsdx" })).rejects.toThrow("format is unavailable");
  view.rerender(<ModuleDocumentPane viewer={{ ...viewer, readOnlyReason: "Archive entry" }} active />);
  expect(attached.readOnly).toBe(true);
  expect(attached.saveCopy).toBeUndefined();
  expect(attached.copyExtensions).toBeUndefined();
  await expect(writable.saveCopy!(bytes, { extension: "pdf" })).rejects.toMatchObject({ name: "AbortError" });
  await expect(writable.saveCopy!(bytes, { extension: "drawio" })).rejects.toMatchObject({ name: "AbortError" });
});

it("downloads a draw.io copy by default and a VSDX copy on explicit request", async () => {
  install("enabled", { slug: "taoffice-visio", name: "Visio", kind: "visio", extension: "drawio" });
  render(<ModuleDocumentPane viewer={{ ...viewer, path: "/tmp/plan.drawio" }} active />);

  const downloads: string[] = [];
  const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
    downloads.push(this.download);
  });
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL = vi.fn(() => "blob:visio-copy");
    static revokeObjectURL = vi.fn();
  });
  vi.useFakeTimers();
  try {
    const bytes = new Uint8Array([1]);
    await expect(attached.saveCopy!(bytes)).resolves.toBe("plan - copy.drawio");
    await expect(attached.saveCopy!(bytes, { extension: "vsdx" })).resolves.toBe("plan - copy.vsdx");
    expect(downloads).toEqual(["plan - copy.drawio", "plan - copy.vsdx"]);
  } finally {
    vi.runOnlyPendingTimers();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    click.mockRestore();
  }
});

it("wires Craft menu document switching and guarded closing with focus return across writable and read-only tabs", async () => {
  const firstViewer = { path: "/tmp/first.docx", kind: "document" as const };
  const secondViewer = { path: "/tmp/second.docx", kind: "document" as const, readOnlyReason: "Disk version, read only" };
  const otherViewer = { path: "/tmp/other.xlsx", kind: "document" as const };
  install("enabled", { slug: "taoffice-word", name: "Word", kind: "word", extension: "docx" });
  useExplorerStore.setState({
    tabs: [
      { id: "doc-1", type: "file-viewer", title: "first.docx", closable: true, fileViewer: firstViewer, fileWorkspace: "taoffice-word" },
      { id: "doc-2", type: "file-viewer", title: "second.docx", closable: true, fileViewer: secondViewer, fileWorkspace: "taoffice-word" },
      { id: "doc-3", type: "file-viewer", title: "other.xlsx", closable: true, fileViewer: otherViewer, fileWorkspace: "taoffice-excel" },
    ],
    activeDocumentTabs: { "taoffice-word": "doc-1", "taoffice-excel": "doc-3" },
  });
  const trigger = document.body.appendChild(document.createElement("iframe"));
  trigger.tabIndex = 0;
  try {
    const view = render(<>
      <ModuleDocumentPane viewer={firstViewer} active workspaceTab={{ id: "doc-1", workspace: "taoffice-word" }} />
      <ViewerCloseDialog />
    </>);
    expect(attachedInput.workspaceDocuments).toEqual([
      { id: "doc-1", title: "first.docx", active: true, dirty: false },
      { id: "doc-2", title: "second.docx", active: false, dirty: false },
    ]);

    act(() => { attached.switchDocument?.("doc-3"); });
    expect(useExplorerStore.getState().activeDocumentTabs["taoffice-word"]).toBe("doc-1");
    act(() => { attached.switchDocument?.("doc-2"); });
    expect(useExplorerStore.getState().activeDocumentTabs["taoffice-word"]).toBe("doc-2");

    const discard = vi.fn();
    let release!: () => void;
    act(() => {
      release = attached.trackDraft!({ save: vi.fn(async () => false), discard });
    });
    expect(attachedInput.workspaceDocuments?.[0].dirty).toBe(true);
    act(() => { attached.closeDocument?.(trigger); });
    expect(await screen.findByTestId("viewer-close-dialog")).toBeVisible();
    fireEvent.click(screen.getByTestId("viewer-close-cancel"));
    expect(screen.queryByTestId("viewer-close-dialog")).toBeNull();
    expect(document.activeElement).toBe(trigger);
    expect(useExplorerStore.getState().tabs.map((tab) => tab.id)).toEqual(["doc-1", "doc-2", "doc-3"]);

    act(() => { attached.closeDocument?.(trigger); });
    fireEvent.click(await screen.findByTestId("viewer-close-discard"));
    await vi.waitFor(() => expect(useExplorerStore.getState().tabs.map((tab) => tab.id)).toEqual(["doc-2", "doc-3"]));
    expect(discard).toHaveBeenCalledOnce();
    act(() => { release(); });

    view.rerender(<>
      <ModuleDocumentPane viewer={secondViewer} active workspaceTab={{ id: "doc-2", workspace: "taoffice-word" }} />
      <ViewerCloseDialog />
    </>);
    expect(attached.readOnly).toBe(true);
    expect(attached.closeDocument).toBeTypeOf("function");
    act(() => { attached.closeDocument?.(trigger); });
    expect(useExplorerStore.getState().tabs.map((tab) => tab.id)).toEqual(["doc-3"]);
  } finally {
    trigger.remove();
  }
});
