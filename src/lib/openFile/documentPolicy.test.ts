import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useDocumentPreferenceStartup } from "../../layouts/main/useDocumentPreferenceStartup";
import { documentPolicyStub } from "../../stubs/documentPolicyStub";
import { useVaultStore } from "../../stores/vaultStore";
import { deferred } from "../tests/pluginFrontendHarness";
import {
  documentPreferenceVersion,
  listenDocumentPreference,
  prepareDocumentPreference,
  readDocumentPreference,
  saveDocumentPreference,
  type DocumentPreference,
} from "./documentPolicy";
import { LEGACY_FILE_OPEN_KEY as FILE, LEGACY_MARKER_KEY as MARKER } from "./legacyDocumentEvidence";

const api = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", async original => ({
  ...await original<typeof import("@tauri-apps/api/core")>(), invoke: api.invoke,
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: api.listen }));

const key = "taomni.core.localDocument.v1";
const revision = "window-token:profile-generation:2:pending:0";
const pending: DocumentPreference = {
  revision, scripts: false, stored: false, migration: "pending", authorScriptsAllowed: false,
};
const response = (changes: Partial<DocumentPreference> = {}, accepted = true) => ({
  accepted, preference: { ...pending, ...changes },
});
const stage = response({ migration: "needs-evidence" });
const staged = response({ migration: "staged" });
const ready = () => true;
const prior = useVaultStore.getState();

beforeEach(() => {
  vi.resetAllMocks();
  localStorage.clear();
  useVaultStore.setState({ state: "unlocked", securityEpoch: 2, requiresUnlock: false, transitionPending: false });
  api.invoke.mockImplementation(async (command, args) => {
    expect(command).toBe("core_document_policy");
    return documentPolicyStub(args.request);
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  localStorage.clear();
  useVaultStore.setState(prior, true);
});

describe("local document preference receipts", () => {
  it("does not read old keys or run a migration with the legacy writer installed", async () => {
    const observe = vi.fn();
    const saved = await prepareDocumentPreference(ready, observe);
    expect(saved).toEqual({ ...pending, revision: "pending:0" });
    expect(api.invoke).toHaveBeenCalledExactlyOnceWith("core_document_policy", { request: { op: "read" } });
    expect(observe).not.toHaveBeenCalled();
    expect(localStorage.length).toBe(0);
  });

  it("a passive preview never stages, even when Core needs the legacy evidence", async () => {
    api.invoke.mockResolvedValueOnce(stage);
    expect(await readDocumentPreference()).toEqual(stage.preference);
    expect(api.invoke).toHaveBeenCalledTimes(1);
  });

  it("only sends the whitelisted scalar evidence on a live request, with no old writes", async () => {
    const source = JSON.stringify({
      htmlScripts: false, htmlNetwork: "ask", htmlProxyMode: "custom", htmlCustomProxy: { host: "old.example" },
    });
    localStorage.setItem(FILE, source);
    api.invoke.mockResolvedValueOnce(stage).mockResolvedValueOnce(staged);
    expect(await prepareDocumentPreference(ready)).toEqual(staged.preference);
    expect(api.invoke).toHaveBeenLastCalledWith("core_document_policy", { request: {
      op: "stage", expected: revision, evidence: {
        marker: { kind: "missing" }, fileOpenScripts: { kind: "value", value: false },
      },
    } });
    expect(localStorage.getItem(FILE)).toBe(source);
    expect(localStorage.getItem(MARKER)).toBeNull();
  });

  it("does not queue observations for replaced windows, including replacement while reading", async () => {
    const observe = vi.fn();
    api.invoke.mockResolvedValue(stage);
    await prepareDocumentPreference(() => false, observe);
    expect(observe).not.toHaveBeenCalled();
    await prepareDocumentPreference(vi.fn().mockReturnValueOnce(true).mockReturnValue(false), observe);
    expect(observe).toHaveBeenCalledOnce();
    expect(api.invoke).toHaveBeenCalledTimes(2);
    expect(api.invoke.mock.calls.every(([, args]) => args.request.op === "read")).toBe(true);
  });

  it("reports an incomplete staging attempt and permits a new read", async () => {
    api.invoke.mockResolvedValueOnce(stage).mockResolvedValueOnce(stage).mockResolvedValueOnce(staged);
    await expect(prepareDocumentPreference(ready)).rejects.toThrow("DOCUMENT_POLICY_STORAGE");
    const observe = vi.fn();
    expect(await prepareDocumentPreference(ready, observe)).toEqual(staged.preference);
    expect(observe).not.toHaveBeenCalled();
  });

  it("requires confirmation, retains an explicit choice on reload and rejects a stale edit", async () => {
    await expect(saveDocumentPreference("pending:0", true, false)).rejects.toThrow("DENIED");
    expect(api.invoke).not.toHaveBeenCalled();
    expect(() => documentPolicyStub({ op: "save", expected: "pending:0", scripts: true, confirmed: false }))
      .toThrow("DENIED");
    const first = await saveDocumentPreference("pending:0", true, true);
    expect(first.accepted).toBe(true);
    expect(first.preference).toEqual({ ...pending, revision: "pending:1", scripts: true, stored: true });
    expect(await readDocumentPreference()).toEqual(first.preference);
    const stale = await saveDocumentPreference("pending:0", false, false);
    expect(stale).toEqual({ ...first, accepted: false });
    const disabled = await saveDocumentPreference("pending:1", false, false);
    expect(disabled.preference).toMatchObject({ scripts: false, revision: "pending:2", stored: true, authorScriptsAllowed: false });
    expect(JSON.parse(localStorage.getItem(key)!)).toEqual({ scripts: false, revision: 2, migration: "pending" });
  });

  it.each(["migrated", "no-source", "conflict", "invalid", "unreadable"])(
    "a committed %s result does not rerun legacy reads or authorize execution", async migration => {
      localStorage.setItem(key, JSON.stringify({ migration, scripts: true, revision: 14 }));
      const observe = vi.fn();
      expect(await prepareDocumentPreference(ready, observe)).toMatchObject({
        revision: "document:14", scripts: true, stored: true, authorScriptsAllowed: false, migration,
      });
      expect(observe).not.toHaveBeenCalled();
      expect((await saveDocumentPreference("document:14", false, false)).preference.migration).toBe(migration);
    },
  );

  it.each([
    { scripts: true }, { migration: "migrated" }, { revision: "document:1" }, { revision: "pending:01" },
    { revision: "pending:1" }, { stored: true }, { migration: "other" }, { authorScriptsAllowed: true },
    { revision: "private:pending:9223372036854775808", stored: true },
  ])("rejects an inconsistent receipt %j", async change => {
    api.invoke.mockResolvedValue({ accepted: true, preference: { ...pending, ...change } });
    await expect(readDocumentPreference()).rejects.toThrow("STORAGE");
  });

  it("exposes only a decimal counter, including values outside the JS safe integer range", () => {
    const saved = { ...pending, stored: true, revision: "window-token:epoch:pending:9223372036854775807" };
    expect(documentPreferenceVersion(saved)).toEqual("9223372036854775807");
  });

  it("rejects contradictory successful saves and invalid renderer storage", async () => {
    localStorage.setItem(key, "broken");
    await expect(readDocumentPreference()).rejects.toThrow();
    api.invoke.mockResolvedValueOnce(response({ stored: true, revision: "pending:1" }));
    await expect(saveDocumentPreference("pending:0", true, true)).rejects.toThrow("STORAGE");
    api.invoke.mockResolvedValueOnce(response({ stored: true, revision: "pending:1" }));
    await expect(saveDocumentPreference("pending:1", false, false)).rejects.toThrow("STORAGE");
  });

  it("releases the successful listener if the other subscription fails", async () => {
    const stop = vi.fn();
    api.listen.mockResolvedValueOnce(stop).mockRejectedValueOnce(new Error());
    const dispose = await listenDocumentPreference(vi.fn());
    expect(api.listen.mock.calls.map(([name]) => name)).toEqual(["core://document-policy", "core://web-link-policy"]);
    dispose();
    expect(stop).toHaveBeenCalledOnce();
  });
});

describe("main-window startup", () => {
  it("stages only after unlock and discards an earlier generation in flight", async () => {
    useVaultStore.setState({ state: "locked", requiresUnlock: true });
    const first = deferred<typeof stage>();
    api.invoke.mockReturnValueOnce(first.promise).mockResolvedValueOnce(stage).mockResolvedValueOnce(staged);
    renderHook(() => useDocumentPreferenceStartup());
    expect(api.invoke).not.toHaveBeenCalled();
    act(() => useVaultStore.setState({ state: "unlocked", requiresUnlock: false, securityEpoch: 3 }));
    expect(api.invoke).toHaveBeenCalledOnce();
    act(() => useVaultStore.setState({ transitionPending: true, securityEpoch: 4 }));
    await act(async () => first.resolve(stage));
    expect(api.invoke).toHaveBeenCalledOnce();
    act(() => useVaultStore.setState({ transitionPending: false }));
    await waitFor(() => expect(api.invoke).toHaveBeenCalledTimes(3));
    expect(api.invoke.mock.calls.map(([, args]) => args.request.op)).toEqual(["read", "read", "stage"]);
  });

  it("does not queue old observations after the main layout is unmounted", async () => {
    const first = deferred<typeof stage>();
    api.invoke.mockReturnValueOnce(first.promise);
    const view = renderHook(() => useDocumentPreferenceStartup());
    view.unmount();
    await act(async () => first.resolve(stage));
    expect(api.invoke).toHaveBeenCalledOnce();
  });
});
