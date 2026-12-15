import { beforeEach, expect, it, vi } from "vitest";
import { usePluginFrontendStore } from "../../stores/pluginFrontendStore";
import { createOfficeDocument } from "./documentCreation";
import { listPlugins } from "../ipc/plugin";
import { loadPluginFrontend } from "../pluginLoader";
import type { PluginRecord } from "../pluginRegistry";

vi.mock("../ipc/plugin", () => ({ listPlugins: vi.fn() }));
vi.mock("../pluginFrontendHost", () => ({ installPluginFrontendHost: vi.fn() }));
vi.mock("../pluginLoader", () => ({ loadPluginFrontend: vi.fn() }));
vi.mock("../pluginRegistry", () => ({
  PLUGIN_CORE_API_VERSION: "1",
  validatePluginManifest: (manifest: unknown) => ({ ok: true, manifest }),
}));

const label = (_zh: string, en: string) => en;
const word = {
  slug: "taoffice-word", lifecycle: "enabled",
  manifest: { slug: "taoffice-word", version: "1.0.0", permissions: ["fs.readUserFile"], document: { extensions: ["docx"] } },
} as PluginRecord;

beforeEach(() => {
  vi.clearAllMocks();
  usePluginFrontendStore.setState(usePluginFrontendStore.getInitialState());
  vi.mocked(listPlugins).mockResolvedValue([word]);
  vi.mocked(loadPluginFrontend).mockResolvedValue({
    createDocument: () => Uint8Array.of(80, 75),
  } as unknown as Awaited<ReturnType<typeof loadPluginFrontend>>);
});

it("loads the registry on the first New command without an open renderer", async () => {
  expect(await createOfficeDocument("docx", label)).toEqual(Uint8Array.of(80, 75));
  expect(listPlugins).toHaveBeenCalledWith(["taoffice-word"]);
  expect(loadPluginFrontend).toHaveBeenCalledOnce();
});

it("resolves a missing module to installation guidance instead of an indefinite check", async () => {
  vi.mocked(listPlugins).mockResolvedValue([]);
  await expect(createOfficeDocument("docx", label)).rejects.toThrow(/Install/);
  expect(loadPluginFrontend).not.toHaveBeenCalled();
});
