import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { setLocale } from "../../lib/i18n";
import { deferred, moduleRecord } from "../../lib/tests/pluginFrontendHarness";
import { usePluginFrontendStore } from "../../stores/pluginFrontendStore";
import { viewerReadBytes, type ViewerBytes } from "../../lib/viewer";
import { sftpOpenPath } from "../../lib/sftp";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { ModuleDocumentPane, type ModuleDocumentInput } from "./ModuleDocumentPane";

let attached: ModuleDocumentInput["document"];
vi.mock("../plugins/PluginTabPane", () => ({
  PluginTabPane: ({ componentProps }: { componentProps: ModuleDocumentInput }) => {
    attached = componentProps.document;
    return <p>{attached.name}</p>;
  },
}));
vi.mock("../../lib/sftp", async (original) => ({
  ...await original<typeof import("../../lib/sftp")>(), sftpOpenPath: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("../../lib/settingsNavigation", () => ({ openSettingsSection: vi.fn() }));
vi.mock("../../lib/viewer", () => ({ viewerReadBytes: vi.fn() }));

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
  usePluginFrontendStore.setState({ status: "ready", pending: new Set(), records: {}, epochs: {}, attach: () => () => {} });
});
afterEach(cleanup);

it("shows the document owner and lets the user explicitly open the store or system app", async () => {
  render(<ModuleDocumentPane viewer={viewer} active />);
  expect(screen.getByText("Excel is not installed")).toBeVisible();
  expect(viewerReadBytes).not.toHaveBeenCalled();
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
  const pending = deferred<ViewerBytes>();
  vi.mocked(viewerReadBytes).mockReturnValueOnce(pending.promise);
  const read = first.read();
  expect(viewerReadBytes).toHaveBeenCalledWith(viewer.path);
  act(() => install("disabled"));
  pending.resolve({ bytes: [42], mime: "application/octet-stream", size: 1 });
  await expect(read).rejects.toMatchObject({ name: "AbortError" });
  await expect(first.read()).rejects.toMatchObject({ name: "AbortError" });
  act(() => install("enabled"));
  expect(attached).not.toBe(first);
  view.unmount();
  await expect(attached.read()).rejects.toMatchObject({ name: "AbortError" });
  expect(viewerReadBytes).toHaveBeenCalledTimes(1);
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
  vi.mocked(viewerReadBytes).mockResolvedValueOnce({ bytes: [80, 75], mime: "application/octet-stream", size: 2 });
  render(<ModuleDocumentPane viewer={{ ...viewer, path }} active />);

  expect(screen.getByRole("status")).toHaveTextContent("Read-only preview for macro-enabled files");
  expect(attached.readOnly).toBe(true);
  expect(attached.saveOriginal).toBeUndefined();
  expect(attached.saveCopy).toBeUndefined();
  expect(attached.trackDraft).toBeUndefined();
  expect(await attached.read()).toHaveProperty("size", 2);
  expect(viewerReadBytes).toHaveBeenCalledWith(path);
});

it("offers Visio page exports only on a writable Visio source", async () => {
  const viewer = { path: "/tmp/plan.vsdx", kind: "document" as const };
  install("enabled", { slug: "taoffice-visio", name: "Visio", kind: "visio", extension: "vsdx" });
  const view = render(<ModuleDocumentPane viewer={viewer} active />);
  expect(attached.copyExtensions).toEqual(["svg", "pdf"]);
  const writable = attached;
  await expect(writable.saveCopy!(new Uint8Array([1]), { extension: "mp4" })).rejects.toThrow("format is unavailable");
  view.rerender(<ModuleDocumentPane viewer={{ ...viewer, readOnlyReason: "Archive entry" }} active />);
  expect(attached.saveCopy).toBeUndefined();
  expect(attached.copyExtensions).toBeUndefined();
  await expect(writable.saveCopy!(new Uint8Array([1]), { extension: "pdf" })).rejects.toMatchObject({ name: "AbortError" });
});
