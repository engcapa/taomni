import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useDocumentStore } from "../../stores/documentStore";
import { useVaultStore } from "../../stores/vaultStore";
import type { ViewerVaultStatus } from "../ipc/localHtmlVault";
import { localHtmlTransport, type LocalHtmlPreview, type LocalHtmlReference } from "../ipc/localHtml";
import { closeHtmlSelection } from "./localHtmlClose";
import { abortHtmlPrompt, beginOperation, endOperation, resetOperationStateForTests, useHtmlClosePromptStore } from "./localHtmlClosePrompt";
import { LocalHtmlOwner } from "./localHtmlOwner";
import { defaultLocalHtmlUiState, loadLocalHtmlUiState, saveLocalHtmlUiState } from "./localHtmlTransferState";
import { HtmlVaultObserver, unlockForDocumentReview } from "./localHtmlVault";
import { offlineHtml } from "./offlineHtml";
import { documentPathKey } from "./pathIdentity";

const native = vi.hoisted(() => ({
  status: vi.fn<() => Promise<ViewerVaultStatus>>(),
  confirmCover: vi.fn(), listen: vi.fn(), gate: vi.fn(),
}));
vi.mock("../ipc/localHtmlVault", () => ({ localHtmlVaultIpc: native }));
vi.mock("../runtime", async importOriginal => ({
  ...await importOriginal<typeof import("../runtime")>(), isTauriRuntime: () => true,
}));
vi.mock("../vaultGate", () => ({ ensureVaultReady: native.gate }));

const original = useDocumentStore.getState();
const vault = useVaultStore.getState();
const ref: LocalHtmlReference = {
  id: "draft", generation: 2, path: "/docs/local.htm", name: "local.htm", source: "local", readOnlyReason: null,
};
const file: LocalHtmlPreview = {
  ...ref, generation: 1, token: "private", url: "http://taomni-preview.localhost/private/local.htm", allowScripts: false,
};
const key = documentPathKey(ref.path);
const waiting = { epoch: 1, locked: true, covered: true, pending: true, reviewRequired: false };
const unlocked = { ...waiting, epoch: 2, locked: false, covered: false };
const lease = { label: "html-preview-" + "a".repeat(32), instance: "first" };
const pending = vi.fn<() => Promise<LocalHtmlReference[]>>();
const snapshot = vi.fn<() => Promise<LocalHtmlPreview[]>>();
const attach = vi.fn();
let owner: LocalHtmlOwner;
let observer: HtmlVaultObserver;

beforeEach(async () => {
  vi.resetAllMocks();
  native.status.mockResolvedValue(waiting);
  native.confirmCover.mockResolvedValue(undefined);
  pending.mockResolvedValueOnce([]).mockResolvedValue([ref]);
  snapshot.mockResolvedValue([file]);
  attach.mockResolvedValueOnce(lease).mockResolvedValue({ ...lease, instance: "second" });
  owner = new LocalHtmlOwner({ ...localHtmlTransport, attach, pending, snapshot });
  await owner.synchronize();
  observer = new HtmlVaultObserver(owner, true);
  useDocumentStore.setState({ ...original, documents: {} }, true);
  useDocumentStore.getState().createUntitled(ref.path, { dirty: true, content: "private draft" });
});

afterEach(() => {
  observer.dispose();
  offlineHtml.invalidate();
  useDocumentStore.setState(original, true);
  useVaultStore.setState(vault, true);
  abortHtmlPrompt();
  resetOperationStateForTests();
  document.body.replaceChildren();
  localStorage.clear();
});

describe("Vault suspension of an offline window", () => {
  it("retires the real prompt, tab history and capability before the cover acknowledgement", async () => {
    saveLocalHtmlUiState(ref.id, { ...defaultLocalHtmlUiState(), lastGeneration: file.generation, split: true });
    const result = closeHtmlSelection(owner, owner.getSnapshot(), [file.id], "close");
    expect(useHtmlClosePromptStore.getState().active).toBe(true);
    let atConfirmation: unknown;
    native.confirmCover.mockImplementation(async () => {
      atConfirmation = {
        view: owner.getSnapshot(), lease: owner.exitInstance(), prompt: useHtmlClosePromptStore.getState().active,
        ui: loadLocalHtmlUiState(ref.id),
      };
    });
    await observer.refresh();
    expect(atConfirmation).toEqual({
      view: { documents: [], activeId: null, covered: true }, lease: undefined, prompt: false,
      ui: defaultLocalHtmlUiState(),
    });
    await expect(result).resolves.toBe(false);
    expect(beginOperation("close")).toBe(true);
    endOperation();
    expect(native.confirmCover).toHaveBeenCalledWith(1);
    expect(snapshot).toHaveBeenCalledOnce();
    native.status.mockResolvedValue(unlocked);
    await observer.refresh();
    expect(owner.getSnapshot()).toMatchObject({ documents: [], pending: [ref], activeId: ref.id });
    expect(useDocumentStore.getState().documents[key]).toMatchObject({ dirty: true, content: "private draft" });
    expect(snapshot).toHaveBeenCalledOnce();
  });

  it("never acknowledges an unredacted WebView or an older epoch", async () => {
    const frame = document.createElement("iframe");
    frame.dataset.testid = "html-frame";
    document.body.append(frame);
    await observer.refresh();
    expect(native.confirmCover).not.toHaveBeenCalled();
    frame.remove();
    await observer.refresh();
    expect(native.confirmCover).toHaveBeenCalledExactlyOnceWith(1);
    native.status.mockResolvedValueOnce(unlocked);
    await observer.refresh();
    const recovered = owner.getSnapshot();
    await observer.refresh();
    expect(owner.getSnapshot()).toBe(recovered);
    expect(native.confirmCover).toHaveBeenCalledOnce();
  });

  it("drops an older unlock result and a retired listener without reopening the file", async () => {
    let finish!: (status: ViewerVaultStatus) => void;
    native.status.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const earlier = observer.refresh();
    native.status.mockResolvedValueOnce({ ...waiting, epoch: 3 });
    await observer.refresh();
    finish(unlocked);
    await earlier;
    expect(owner.getSnapshot().covered).toBe(true);
    expect(attach).toHaveBeenCalledOnce();
    const stop = vi.fn();
    native.listen.mockResolvedValueOnce(stop);
    const listening = observer.listen();
    observer.dispose();
    await listening;
    expect(stop).toHaveBeenCalledOnce();
    await observer.refresh();
    expect(native.status).toHaveBeenCalledTimes(2);
  });

  it("does not re-read live sessions on an unlock that raced the first lock event", async () => {
    native.status.mockResolvedValue({ ...unlocked, covered: true });
    await observer.refresh();
    expect(native.confirmCover).toHaveBeenCalledExactlyOnceWith(2);
    expect(owner.exitInstance()).toBe("second");
    expect(owner.getSnapshot().pending).toEqual([ref]);
    expect(snapshot).toHaveBeenCalledOnce();
  });

  it("keeps the owner covered while approval is unavailable and retries on a fresh status", async () => {
    native.status.mockResolvedValue({ ...unlocked, covered: true });
    native.confirmCover.mockRejectedValueOnce(new Error("window unavailable"));
    await observer.refresh();
    expect(owner.getSnapshot().covered).toBe(true);
    expect(attach).toHaveBeenCalledOnce();
    await observer.refresh();
    expect(owner.getSnapshot().pending).toEqual([ref]);
  });

  it("does not let an unmounted observer publish a pending answer from another transition", async () => {
    let finish!: (refs: LocalHtmlReference[]) => void;
    pending.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    native.status.mockResolvedValue({ ...unlocked, covered: true });
    const receiving = observer.refresh();
    await vi.waitFor(() => expect(pending).toHaveBeenCalledTimes(2));
    observer.dispose();
    finish([ref]);
    await receiving;
    expect(owner.getSnapshot()).toEqual({ documents: [], activeId: null, covered: true });
    expect(owner.exitInstance()).toBeUndefined();
  });

  it("refuses a main-window resume while a failed lock still requires a user unlock", async () => {
    observer.dispose();
    observer = new HtmlVaultObserver(owner, false);
    useVaultStore.setState({ state: "locked", requiresUnlock: true });
    observer.lockNow();
    native.status.mockResolvedValue(unlocked);
    await observer.refresh();
    expect(owner.getSnapshot().covered).toBe(true);
    expect(attach).toHaveBeenCalledOnce();
    useVaultStore.setState({ state: "unlocked", requiresUnlock: false });
    await observer.refresh();
    expect(owner.getSnapshot().pending).toEqual([ref]);
    expect(snapshot).toHaveBeenCalledOnce();
  });

  it("requires a fresh unlock only when a detached editor has to be reviewed", async () => {
    useVaultStore.setState({ state: "locked", requiresUnlock: true });
    await expect(unlockForDocumentReview()).resolves.toBe(true);
    expect(native.gate).not.toHaveBeenCalled();
    native.status.mockResolvedValue({ ...waiting, covered: false, pending: false, reviewRequired: true });
    native.gate.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    await expect(unlockForDocumentReview()).resolves.toBe(false);
    await expect(unlockForDocumentReview()).resolves.toBe(false);
    native.gate.mockImplementationOnce(async () => {
      useVaultStore.setState({ state: "unlocked", requiresUnlock: false });
      return true;
    });
    await expect(unlockForDocumentReview()).resolves.toBe(true);
    expect(native.gate).toHaveBeenCalledTimes(3);
  });
});
