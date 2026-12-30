import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useDocumentStore } from "../../stores/documentStore";
import { localHtmlTransport, type LocalHtmlPreview, type LocalHtmlReference } from "../ipc/localHtml";
import { localHtmlMailIpc } from "../ipc/localHtmlMail";
import { refreshMailPreviews, trackMailPreviews } from "./localHtmlMail";
import { LocalHtmlOwner, orderedHtmlReferences } from "./localHtmlOwner";
import { defaultLocalHtmlUiState, loadLocalHtmlUiState, saveLocalHtmlUiState } from "./localHtmlTransferState";
import { documentPathKey } from "./pathIdentity";
import { attachViewerHost } from "./viewerHosts";

vi.mock("../ipc/localHtmlMail", () => ({ localHtmlMailIpc: { listen: vi.fn() } }));
const file = (id: string, mail = true): LocalHtmlPreview => ({
  id, path: "/docs/" + id + ".html", name: id + ".html", generation: 1,
  source: mail ? "mail-attachment" : "local", readOnlyReason: mail ? "mail-attachment" : null,
  token: "private-" + id, url: "http://taomni-preview.localhost/private-" + id + "/" + id + ".html",
  allowScripts: false,
});
const doc = file("mail");
const ordinary = file("draft", false);
const key = documentPathKey(doc.path);
const original = useDocumentStore.getState();
const snapshot = vi.fn<() => Promise<LocalHtmlPreview[]>>();
const pending = vi.fn<() => Promise<LocalHtmlReference[]>>();
const live = () => true;

function owner(detached = false) {
  const lease = { label: detached ? "html-preview-" + "a".repeat(32) : "main", instance: "one" };
  return new LocalHtmlOwner({ ...localHtmlTransport, attach: async () => lease, snapshot, pending });
}

beforeEach(() => {
  vi.resetAllMocks();
  snapshot.mockResolvedValue([doc, ordinary]);
  pending.mockResolvedValue([]);
  useDocumentStore.setState({ ...original, documents: {} }, true);
  const text = useDocumentStore.getState().createUntitled(doc.path, { content: "private", dirty: false });
  useDocumentStore.setState({ documents: { [key]: { ...text, readOnly: true, readOnlyReason: "Mail" } } });
  saveLocalHtmlUiState(doc.id, { ...defaultLocalHtmlUiState(), lastGeneration: doc.generation, split: true });
});

afterEach(() => {
  useDocumentStore.setState(original, true);
  localStorage.clear();
});

describe("Mail permission wakeups", () => {
  it("removes only retired Mail views and their clean source even during a pending read", async () => {
    const service = owner();
    await service.synchronize();
    const old = useDocumentStore.getState().documents[key];
    useDocumentStore.setState({ documents: { [key]: { ...old, loading: true } } });
    const release = vi.spyOn(useDocumentStore.getState(), "release");
    try {
      snapshot.mockResolvedValue([]);
      await refreshMailPreviews(service, live);
      expect(service.getSnapshot()).toEqual({ activeId: ordinary.id, documents: [ordinary] });
      expect(release).toHaveBeenCalledExactlyOnceWith(doc.path, { temporaryOwner: "native" });
      expect(useDocumentStore.getState().documents[key]).toBeUndefined();
      expect(loadLocalHtmlUiState(doc.id).lastGeneration).toBe(0);
    } finally {
      release.mockRestore();
    }
  });

  it.each(["viewer", "dirty", "saving", "writable"])("preserves a separate %s source owner", async mode => {
    const service = owner();
    await service.synchronize();
    const old = useDocumentStore.getState().documents[key];
    const current = { ...old, dirty: mode === "dirty", saving: mode === "saving",
      readOnlyReason: mode === "writable" ? undefined : "Mail" };
    useDocumentStore.setState({ documents: { [key]: current } });
    const unmount = mode === "viewer" ? attachViewerHost(key, vi.fn()) : undefined;
    try {
      snapshot.mockResolvedValue([ordinary]);
      await refreshMailPreviews(service, live);
      expect(service.getSnapshot().documents).toEqual([ordinary]);
      expect(useDocumentStore.getState().documents[key]).toBe(current);
    } finally {
      unmount?.();
    }
  });

  it("never installs an event response as a new document or drops unrelated pending references", async () => {
    const service = owner(true);
    const ref = ({ id, name, path, generation, source, readOnlyReason }: LocalHtmlPreview) =>
      ({ id, name, path, generation, source, readOnlyReason });
    snapshot.mockResolvedValue([]);
    pending.mockResolvedValue([ref(doc), ref(ordinary)]);
    await service.synchronize();
    snapshot.mockResolvedValue([file("unrelated")]);
    await refreshMailPreviews(service, live);
    expect(orderedHtmlReferences(service.getSnapshot())).toEqual([ref(doc), ref(ordinary)]);
    pending.mockResolvedValue([]);
    await refreshMailPreviews(service, live);
    expect(orderedHtmlReferences(service.getSnapshot())).toEqual([ref(ordinary)]);
    expect(service.getSnapshot().activeId).toBe(ordinary.id);
  });

  it("ignores stale, failed and forged wakeups and never revokes a live view", async () => {
    const service = owner();
    await service.synchronize();
    const original = service.getSnapshot();
    await refreshMailPreviews(service, live);
    snapshot.mockRejectedValueOnce(new Error("unavailable"));
    await expect(refreshMailPreviews(service, live)).rejects.toMatchObject({ code: "UNAVAILABLE" });
    let active = true;
    snapshot.mockImplementationOnce(async () => { active = false; return []; });
    await refreshMailPreviews(service, () => active);
    expect(service.getSnapshot()).toBe(original);
    expect(loadLocalHtmlUiState(doc.id).lastGeneration).toBe(doc.generation);
    expect(useDocumentStore.getState().documents[key].content).toBe("private");
  });

  it("coalesces wakeups, retries on focus and detaches a late listener", async () => {
    const service = owner();
    await service.synchronize();
    const unlisten = vi.fn();
    let resolve!: (stop: () => void) => void;
    vi.mocked(localHtmlMailIpc.listen).mockReturnValueOnce(new Promise(done => { resolve = done; }));
    const stop = trackMailPreviews(service);
    const wake = vi.mocked(localHtmlMailIpc.listen).mock.calls[0][0];
    snapshot.mockRejectedValueOnce({ code: "UNAVAILABLE" }).mockResolvedValue([]);
    wake();
    window.dispatchEvent(new Event("focus"));
    wake();
    await vi.waitFor(() => expect(service.getSnapshot().documents).toEqual([ordinary]));
    expect(snapshot).toHaveBeenCalledTimes(3);
    stop();
    resolve(unlisten);
    await vi.waitFor(() => expect(unlisten).toHaveBeenCalledOnce());
    window.dispatchEvent(new Event("focus"));
    wake();
    expect(snapshot).toHaveBeenCalledTimes(3);
  });
});
