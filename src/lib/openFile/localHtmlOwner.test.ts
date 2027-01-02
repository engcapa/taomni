import { describe, expect, it, vi } from "vitest";
import type { LocalHtmlGrant, LocalHtmlPreview, LocalHtmlReceipt, LocalHtmlTransport } from "../ipc/localHtml";
import { LocalHtmlOwner, localPreviewFailure, orderedHtmlReferences } from "./localHtmlOwner";

const lease = { label: "main", instance: "one" };
const request = { path: "/docs/main.html", documentKey: "/docs/main.html", source: "local" as const };
const grant: LocalHtmlGrant = {
  grantId: "grant", source: "local", path: request.path, name: "main.html",
  ownerWindow: lease.label, expiresAt: Date.now() + 60_000, identityKey: "file-v1",
};
function preview(id = "a", generation = 1, name = "main.html"): LocalHtmlPreview {
  const token = `private-${id}-v${generation}`;
  return {
    id, path: "/docs/" + name, name, generation, source: "local", readOnlyReason: null, allowScripts: false,
    token, url: `http://taomni-preview.localhost/${token}/${name}`,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => { resolve = done; });
  return { promise, resolve };
}

function setup() {
  const transport = {
    attach: vi.fn<LocalHtmlTransport["attach"]>().mockResolvedValue(lease),
    grant: vi.fn<LocalHtmlTransport["grant"]>().mockResolvedValue(grant),
    open: vi.fn<LocalHtmlTransport["open"]>().mockResolvedValue({ kind: "opened", preview: preview() }),
    focus: vi.fn<LocalHtmlTransport["focus"]>().mockRejectedValue({ code: "STALE_OWNER", detailId: "other-window" }),
    acceptFocus: vi.fn<LocalHtmlTransport["acceptFocus"]>(),
    cancelFocus: vi.fn<LocalHtmlTransport["cancelFocus"]>().mockResolvedValue(undefined),
    detach: vi.fn<LocalHtmlTransport["detach"]>().mockResolvedValue(undefined),
    receiveDetach: vi.fn<LocalHtmlTransport["receiveDetach"]>(),
    returnToMain: vi.fn<LocalHtmlTransport["returnToMain"]>().mockResolvedValue(undefined),
    acceptReturn: vi.fn<LocalHtmlTransport["acceptReturn"]>(),
    declineReturn: vi.fn<LocalHtmlTransport["declineReturn"]>().mockResolvedValue(undefined),
    pending: vi.fn<LocalHtmlTransport["pending"]>().mockResolvedValue([]),
    reopen: vi.fn<LocalHtmlTransport["reopen"]>(),
    snapshot: vi.fn<LocalHtmlTransport["snapshot"]>().mockResolvedValue([]),
    reload: vi.fn<LocalHtmlTransport["reload"]>().mockResolvedValue(preview("a", 2)),
    close: vi.fn<LocalHtmlTransport["close"]>().mockResolvedValue(undefined),
    closeMany: vi.fn<LocalHtmlTransport["closeMany"]>().mockResolvedValue(undefined),
    revoke: vi.fn<LocalHtmlTransport["revoke"]>().mockResolvedValue(undefined),
  };
  const service = new LocalHtmlOwner(transport);
  const notify = vi.fn();
  const unsubscribe = service.subscribe(notify);
  return { service, transport, notify, unsubscribe };
}

describe("Core offline local HTML transactions", () => {
  it("accepts only the reviewed Mail file and the native read-only reason, with author scripts off", async () => {
    const { service, transport } = setup();
    const selected = { ...request, source: "mail-attachment" as const, readOnlyReason: "Mail · read-only copy" };
    const receipt = { ...grant, source: selected.source, readOnlyReason: selected.source };
    const doc = { ...preview(), source: selected.source, readOnlyReason: selected.source };
    transport.grant.mockResolvedValue(receipt);
    transport.open.mockResolvedValue({ kind: "opened", preview: doc });
    expect(await service.open(selected)).toMatchObject({ kind: "opened", source: selected.source });
    expect(service.getSnapshot().documents[0]).toEqual(doc);
    transport.grant.mockResolvedValueOnce({ ...receipt, path: "/docs/other.html" });
    expect(await service.open(selected)).toMatchObject({ kind: "failed", detailId: "grant-owner" });
    transport.grant.mockResolvedValueOnce({ ...receipt, readOnlyReason: selected.readOnlyReason });
    expect(await service.open(selected)).toMatchObject({ kind: "failed", detailId: "grant-owner" });
    expect(transport.open).toHaveBeenCalledTimes(1);
    expect(transport.revoke).toHaveBeenCalledTimes(2);
    transport.reload.mockResolvedValue({ ...doc, ...preview("a", 2), source: selected.source, readOnlyReason: selected.source, allowScripts: true });
    await expect(service.reload(doc)).rejects.toMatchObject({ detailId: "invalid-document" });
    expect(service.getSnapshot().documents[0]).toEqual(doc);
  });

  it("rejects all Mail requests in detached renderers before prompting the user", async () => {
    const { service, transport } = setup();
    transport.attach.mockResolvedValue({ ...lease, label: "html-preview-other" });
    expect(await service.open({ ...request, source: "mail-attachment" })).toMatchObject({ kind: "failed", detailId: "mail-origin" });
    expect(transport.grant).not.toHaveBeenCalled();
  });

  it("only reports absence for an explicit checked selection and never publishes it", async () => {
    const { service, transport, notify } = setup();
    transport.open.mockResolvedValue({ kind: "unowned" });
    const result = await service.open({ ...request, requestId: "exact" }, "existing");
    expect(result).toEqual({ kind: "unowned" });
    expect(transport.open).toHaveBeenCalledWith(lease, "grant", "exact", "existing");
    await expect(service.open(request)).resolves.toMatchObject({ kind: "failed", code: "STALE_OWNER" });
    transport.open.mockRejectedValueOnce({ code: "NOT_FOUND", detailId: "missing" });
    await expect(service.open(request, "existing")).resolves.toMatchObject({ kind: "failed", code: "NOT_FOUND" });
    expect(transport.revoke).toHaveBeenCalledExactlyOnceWith("grant");
    expect(notify).not.toHaveBeenCalled();
    expect(service.getSnapshot()).toEqual({ documents: [], activeId: null });
  });

  it("checks the requested local file before opening or activating an existing offline document", async () => {
    const { service, transport } = setup();
    transport.grant.mockResolvedValueOnce({ ...grant, path: "/other/main.html" });
    transport.open.mockResolvedValueOnce({ kind: "elsewhere", documentId: "replaced", owner: "html-preview-child" });
    await expect(service.open(request)).resolves.toMatchObject({ kind: "failed", detailId: "grant-owner" });
    expect(transport.revoke).toHaveBeenCalledExactlyOnceWith("grant");
    expect(transport.open).not.toHaveBeenCalled();
    expect(transport.focus).not.toHaveBeenCalled();
    expect(service.getSnapshot().documents).toHaveLength(0);
  });

  it("never forwards a late unowned result after the request is cancelled or the window is replaced", async () => {
    for (const cancel of [true, false]) {
      const { service, transport } = setup();
      const controller = new AbortController();
      transport.open.mockImplementationOnce(async () => {
        if (cancel) controller.abort();
        else service.invalidate();
        return { kind: "unowned" };
      });
      expect(await service.open({ ...request, signal: controller.signal }, "existing"))
        .toEqual({ kind: cancel ? "cancelled" : "stale" });
      expect(transport.close).not.toHaveBeenCalled();
    }
  });

  it("rejects a redirected reuse selection or a new tab and accepts a matching remote acknowledgement", async () => {
    const { service, transport, notify } = setup();
    transport.grant.mockResolvedValueOnce({ ...grant, path: "/other/main.html" });
    await expect(service.open(request, "existing")).resolves.toMatchObject({ kind: "failed", detailId: "grant-owner" });
    expect(transport.open).not.toHaveBeenCalled();
    expect(transport.revoke).toHaveBeenCalledExactlyOnceWith("grant");
    await expect(service.open(request, "existing")).resolves.toMatchObject({ kind: "failed", detailId: "preview-owner" });
    expect(transport.close).toHaveBeenCalledExactlyOnceWith(lease, preview());
    transport.open.mockResolvedValueOnce({ kind: "elsewhere", documentId: "original", owner: "html-preview-child" });
    transport.focus.mockResolvedValueOnce({ id: "original", generation: 7 });
    await expect(service.open({ ...request, requestId: "focus" }, "existing")).resolves.toMatchObject({
      kind: "reused", ownerId: "original", elsewhere: true, previewRef: "preview:original",
    });
    expect(transport.focus).toHaveBeenCalledExactlyOnceWith(lease, "grant", "focus");
    expect(notify).not.toHaveBeenCalled();
  });

  it("covers a locked editor without retaining a public reference and resumes in the original order", async () => {
    const { service, transport } = setup();
    const docs = [preview(), preview("b", 2, "b.htm")];
    transport.snapshot.mockResolvedValueOnce(docs);
    await service.synchronize();
    service.activate("b");
    service.reorder("b", "a", false);
    service.suspend();
    service.suspend();
    expect(service.exitInstance()).toBeUndefined();
    expect(service.getSnapshot()).toEqual({ documents: [], activeId: null, covered: true });
    await expect(service.open(request)).resolves.toMatchObject({ kind: "failed", code: "STALE_OWNER" });
    expect(transport.grant).not.toHaveBeenCalled();
    const restored = docs.map(({ id, generation, path, name, source, readOnlyReason }) =>
      ({ id, generation: generation + 2, path, name, source, readOnlyReason }));
    transport.attach.mockResolvedValueOnce({ ...lease, instance: "two" });
    transport.pending.mockResolvedValueOnce(restored);
    await service.resume();
    expect(orderedHtmlReferences(service.getSnapshot())).toEqual([...restored].reverse());
    expect(service.getSnapshot().activeId).toBe("b");
    expect(transport.snapshot).toHaveBeenCalledTimes(1);
    expect(transport.open).not.toHaveBeenCalled();
    expect(transport.reopen).not.toHaveBeenCalled();
    transport.reopen.mockResolvedValueOnce(preview("b", 5, "b.htm"));
    await service.reopen(restored[1]);
    expect(service.getSnapshot().documents).toEqual([preview("b", 5, "b.htm")]);
  });

  it("rejects a late resume, leaked capabilities and temporary references without uncovering content", async () => {
    const { service, transport } = setup();
    await service.open(request);
    service.suspend();
    const pending = deferred<Awaited<ReturnType<LocalHtmlTransport["pending"]>>>();
    transport.pending.mockReturnValueOnce(pending.promise);
    const stale = service.resume();
    await vi.waitFor(() => expect(transport.pending).toHaveBeenCalled());
    service.suspend();
    pending.resolve([]);
    await expect(stale).rejects.toMatchObject({ code: "STALE_OWNER" });
    for (const item of [preview(), { id: "a", generation: 3, path: "/doc/temp.html",
      source: "remote-temp" as const, readOnlyReason: "temporary", name: "temp.html" }]) {
      transport.pending.mockResolvedValueOnce([item]);
      await expect(service.resume()).rejects.toMatchObject({ code: "STALE_OWNER" });
      expect(service.getSnapshot()).toEqual({ documents: [], activeId: null, covered: true });
    }
    expect(transport.open).toHaveBeenCalledTimes(1);
  });

  it("pairs every grant and open and returns a stable reference without session secrets", async () => {
    const { service, transport, notify, unsubscribe } = setup();
    const first = await service.open(request);
    expect(first).toEqual({
      kind: "opened", ownerId: "a", disposition: "opened", previewRef: "preview:a",
      path: request.path, source: "local",
    });
    const id = transport.grant.mock.calls[0][1].requestId;
    expect(id.length).toBeGreaterThan(0);
    expect(transport.open).toHaveBeenCalledWith(lease, "grant", id);
    expect(transport.revoke).not.toHaveBeenCalled();
    expect(service.getSnapshot()).toEqual({ documents: [preview()], activeId: "a" });
    expect(notify).toHaveBeenCalledTimes(1);
    unsubscribe();
    transport.open.mockResolvedValue({ kind: "reused", preview: preview() });
    await expect(service.open({ ...request, requestId: "chosen" })).resolves.toEqual({
      ...first, kind: "reused", disposition: "focused",
    });
    expect(transport.grant).toHaveBeenLastCalledWith(lease, expect.objectContaining({ requestId: "chosen" }));
    expect(transport.open).toHaveBeenLastCalledWith(lease, "grant", "chosen");
    expect(transport.attach).toHaveBeenCalledTimes(1);
    expect(service.getSnapshot().documents).toHaveLength(1);
    expect(notify).toHaveBeenCalledTimes(1);
  });

  it("does not acquire a lease for cancelled, empty or mismatched selections", async () => {
    const { service, transport } = setup();
    const controller = new AbortController();
    controller.abort();
    expect(await service.open({ ...request, signal: controller.signal })).toEqual({ kind: "cancelled" });
    expect(await service.open({ ...request, stillCurrent: () => false })).toEqual({ kind: "stale" });
    expect(await service.open({ ...request, documentKey: "gone" })).toEqual({ kind: "stale" });
    expect(await service.open({ ...request, path: " " })).toMatchObject({ kind: "failed", code: "NOT_FOUND" });
    expect(transport.attach).not.toHaveBeenCalled();
  });

  it("returns a late grant and preserves cancellation even when the window has already gone", async () => {
    const { service, transport, notify } = setup();
    const pending = deferred<LocalHtmlGrant>();
    transport.grant.mockReturnValueOnce(pending.promise);
    transport.revoke.mockRejectedValueOnce(new Error("destroyed"));
    const controller = new AbortController();
    const opening = service.open({ ...request, signal: controller.signal });
    await vi.waitFor(() => expect(transport.grant).toHaveBeenCalled());
    controller.abort();
    pending.resolve(grant);
    expect(await opening).toEqual({ kind: "cancelled" });
    expect(transport.revoke).toHaveBeenCalledWith("grant");
    expect(transport.open).not.toHaveBeenCalled();
    expect(notify).not.toHaveBeenCalled();
  });

  it.each([{ ownerWindow: "other" }, { source: "workspace" as const }, { readOnlyReason: undefined }])(
    "returns a grant which changed the requested authority %j", async change => {
      const { service, transport } = setup();
      transport.grant.mockResolvedValueOnce({ ...grant, readOnlyReason: "locked", ...change });
      await expect(service.open({ ...request, readOnlyReason: "locked" })).resolves.toMatchObject({
        kind: "failed", code: "STALE_OWNER",
      });
      expect(transport.open).not.toHaveBeenCalled();
      expect(transport.revoke).toHaveBeenCalledWith(grant.grantId);
    },
  );

  it("awaits rollback of a newly created document before another request can adopt it", async () => {
    const { service, transport, notify } = setup();
    const pending = deferred<LocalHtmlReceipt>();
    const closed = deferred<void>();
    transport.open.mockReturnValueOnce(pending.promise);
    transport.close.mockReturnValueOnce(closed.promise);
    let current = true;
    const obsolete = service.open({ ...request, stillCurrent: () => current });
    await vi.waitFor(() => expect(transport.open).toHaveBeenCalledTimes(1));
    const next = service.open(request);
    current = false;
    pending.resolve({ kind: "opened", preview: preview() });
    await vi.waitFor(() => expect(transport.close).toHaveBeenCalledWith(lease, preview()));
    expect(transport.open).toHaveBeenCalledTimes(1);
    expect(notify).not.toHaveBeenCalled();
    transport.open.mockResolvedValueOnce({ kind: "opened", preview: preview("b", 3) });
    closed.resolve();
    expect(await obsolete).toEqual({ kind: "stale" });
    expect(await next).toMatchObject({ kind: "opened", ownerId: "b" });
    expect(service.getSnapshot()).toEqual({ documents: [preview("b", 3)], activeId: "b" });
    expect(transport.revoke).not.toHaveBeenCalled();
    expect(transport.open.mock.calls[0][2]).not.toEqual(transport.open.mock.calls[1][2]);
  });

  it("keeps the active tab and its reused neighbor when an open is cancelled", async () => {
    const { service, transport } = setup();
    transport.snapshot.mockResolvedValue([preview(), preview("b", 2, "other.html")]);
    await service.synchronize();
    service.activate("b");
    const prior = service.getSnapshot();
    const controller = new AbortController();
    transport.open.mockImplementationOnce(async () => {
      controller.abort();
      return { kind: "reused", preview: preview() };
    });
    expect(await service.open({ ...request, signal: controller.signal })).toEqual({ kind: "cancelled" });
    expect(transport.close).not.toHaveBeenCalled();
    expect(transport.revoke).not.toHaveBeenCalled();
    expect(service.getSnapshot()).toBe(prior);
  });

  it("never publishes a cross-window reference as a local document", async () => {
    const { service, transport, notify } = setup();
    transport.open.mockResolvedValue({ kind: "elsewhere", documentId: "elsewhere", owner: "another-window" });
    expect(await service.open(request)).toMatchObject({ kind: "failed", detailId: "other-window" });
    expect(transport.close).not.toHaveBeenCalled();
    expect(transport.revoke).not.toHaveBeenCalled();
    expect(notify).not.toHaveBeenCalled();
  });

  it("requires the other window to acknowledge the original request without a local bearer", async () => {
    const { service, transport, notify } = setup();
    transport.open.mockResolvedValue({ kind: "elsewhere", documentId: "there", owner: "preview-other" });
    const acknowledgement = deferred<{ id: string; generation: number }>();
    transport.focus.mockReturnValueOnce(acknowledgement.promise);
    const opening = service.open({ ...request, requestId: "one-click" });
    await vi.waitFor(() => expect(transport.focus).toHaveBeenCalledWith(lease, "grant", "one-click"));
    expect(notify).not.toHaveBeenCalled();
    acknowledgement.resolve({ id: "there", generation: 3 });
    expect(await opening).toEqual({
      kind: "reused", disposition: "focused", ownerId: "there", previewRef: "preview:there",
      path: request.path, source: "local", elsewhere: true,
    });
    expect(service.getSnapshot()).toEqual({ documents: [], activeId: null });
    expect(transport.close).not.toHaveBeenCalled();
    expect(transport.cancelFocus).not.toHaveBeenCalled();
    transport.focus.mockResolvedValueOnce({ id: "different", generation: 3 });
    await expect(service.open(request)).resolves.toMatchObject({ kind: "failed", code: "STALE_OWNER" });
    expect(notify).not.toHaveBeenCalled();
  });

  it("withdraws an aborted focus request and ignores an acknowledgement after invalidation", async () => {
    const { service, transport, notify } = setup();
    transport.open.mockResolvedValue({ kind: "elsewhere", documentId: "there", owner: "preview-other" });
    const controller = new AbortController();
    const acknowledgement = deferred<{ id: string; generation: number }>();
    transport.focus.mockReturnValueOnce(acknowledgement.promise);
    const opening = service.open({ ...request, requestId: "late", signal: controller.signal });
    await vi.waitFor(() => expect(transport.focus).toHaveBeenCalled());
    controller.abort();
    expect(transport.cancelFocus).toHaveBeenCalledWith(lease, "grant", "late");
    acknowledgement.resolve({ id: "there", generation: 3 });
    expect(await opening).toEqual({ kind: "cancelled" });
    expect(notify).not.toHaveBeenCalled();

    transport.focus.mockImplementationOnce(async () => {
      service.invalidate();
      return { id: "there", generation: 3 };
    });
    expect(await service.open(request)).toEqual({ kind: "stale" });
    expect(transport.cancelFocus).toHaveBeenCalledTimes(2);
    expect(transport.close).not.toHaveBeenCalled();
    expect(service.getSnapshot()).toEqual({ documents: [], activeId: null });
  });

  it("accepts a focus notification only through the current native lease and a matching document", async () => {
    const { service, transport } = setup();
    const other = preview("b", 2, "other.html");
    transport.snapshot.mockResolvedValueOnce([preview(), other]);
    await service.synchronize();
    const notice = "a".repeat(32);
    transport.acceptFocus.mockResolvedValueOnce(other);
    await service.acceptFocus(notice);
    expect(transport.acceptFocus).toHaveBeenCalledWith(lease, notice);
    expect(service.getSnapshot().activeId).toBe("b");
    const previous = service.getSnapshot();
    transport.acceptFocus.mockResolvedValueOnce({ ...preview(), name: "different" });
    await expect(service.acceptFocus(notice)).rejects.toMatchObject({ code: "STALE_OWNER" });
    expect(service.getSnapshot()).toBe(previous);
    await expect(service.acceptFocus("untrusted")).rejects.toMatchObject({ code: "STALE_OWNER" });
    expect(transport.acceptFocus).toHaveBeenCalledTimes(2);
    service.invalidate();
    await expect(service.acceptFocus(notice)).rejects.toMatchObject({ code: "STALE_OWNER" });
    expect(transport.attach).toHaveBeenCalledTimes(1);
  });

  it.each([{ path: "/different.htm" }, { token: "wrong" }, { generation: 0 },
    { source: "mail-attachment" as const }, { url: "https://invalid.example/private" }])(
    "rejects a mismatched entry and cleans up only its new generation %j", async change => {
      const { service, transport, notify } = setup();
      const document = { ...preview(), ...change };
      transport.open.mockResolvedValue({ kind: "opened", preview: document });
      expect(await service.open(request)).toMatchObject({ kind: "failed" });
      expect(transport.close).toHaveBeenCalledWith(lease, document);
      expect(notify).not.toHaveBeenCalled();
    },
  );

  it("does not reflect filesystem paths or unrecognized native errors", async () => {
    const { service, transport } = setup();
    transport.open.mockRejectedValueOnce({
      code: "SOURCE_CHANGED", detailId: "source-changed", retryable: true, message: "private-file",
    });
    const error = await service.open(request);
    expect(error).toMatchObject({ code: "SOURCE_CHANGED", detailId: "source-changed", retryable: true });
    expect(JSON.stringify(error)).not.toContain("private-file");
    expect(transport.revoke).toHaveBeenCalledWith("grant");
    expect(localPreviewFailure({ code: "bogus", detailId: "https://secret.example" }))
      .toMatchObject({ code: "UNAVAILABLE", detailId: undefined });
  });
});

describe("Core offline preview window handoff", () => {
  const label = "html-preview-" + "a".repeat(32);
  const pending = [
    { id: "b", generation: 3, path: "/docs/b.htm", name: "b.htm", source: "local" as const, readOnlyReason: null },
    { id: "a", generation: 4, path: request.path, name: "main.html", source: "local" as const, readOnlyReason: null },
  ];

  it("leaves the source intact until the exact receiver commits the selected set", async () => {
    const { service, transport } = setup();
    transport.snapshot.mockResolvedValueOnce([preview(), preview("b", 2, "b.htm")]);
    await service.synchronize();
    const prior = service.getSnapshot();
    transport.detach.mockRejectedValueOnce({ code: "STALE_OWNER", detailId: "transfer-timeout" });
    await expect(service.detach(prior)).rejects.toMatchObject({ detailId: "transfer-timeout" });
    expect(service.getSnapshot()).toBe(prior);
    service.activate("b");
    await expect(service.detach(prior)).rejects.toMatchObject({ detailId: "transfer-source" });
    expect(transport.detach).toHaveBeenCalledTimes(1);
    const ready = deferred<void>();
    transport.detach.mockReturnValueOnce(ready.promise);
    const current = service.getSnapshot();
    const transfer = service.detach(current);
    await vi.waitFor(() => expect(transport.detach).toHaveBeenCalledTimes(2));
    expect(transport.detach).toHaveBeenLastCalledWith(lease, current.documents, "b");
    expect(service.getSnapshot()).toBe(current);
    ready.resolve();
    await transfer;
    expect(service.getSnapshot()).toEqual({ documents: [], activeId: null });
    expect(transport.close).not.toHaveBeenCalled();
  });

  it("commits an exact return only after the original main window accepts the complete group", async () => {
    const { service, transport } = setup();
    const child = { label, instance: "child" };
    transport.attach.mockResolvedValueOnce(child);
    transport.receiveDetach.mockResolvedValueOnce({ documents: pending, activeId: "a" });
    await service.receiveDetach(label);
    const original = service.getSnapshot();
    await expect(service.returnToMain(original, ["a"])).rejects.toMatchObject({ detailId: "transfer-source" });
    await expect(service.returnToMain(original, ["a", "b"])).rejects.toMatchObject({ detailId: "transfer-source" });
    expect(transport.returnToMain).not.toHaveBeenCalled();
    transport.returnToMain.mockRejectedValueOnce({ code: "STALE_OWNER", detailId: "transfer-cancelled" });
    await expect(service.returnToMain(original, ["b", "a"])).rejects.toMatchObject({ detailId: "transfer-cancelled" });
    expect(service.getSnapshot()).toBe(original);
    const ready = deferred<void>();
    transport.returnToMain.mockReturnValueOnce(ready.promise);
    const sent = service.returnToMain(original, ["b", "a"]);
    await vi.waitFor(() => expect(transport.returnToMain).toHaveBeenCalledTimes(2));
    expect(transport.returnToMain).toHaveBeenLastCalledWith(child, pending, "a");
    expect(service.getSnapshot()).toBe(original);
    ready.resolve();
    await sent;
    expect(service.getSnapshot()).toEqual({ documents: [], activeId: null });
    expect(transport.close).not.toHaveBeenCalled();
    expect(transport.reopen).not.toHaveBeenCalled();
  });

  it("declines only the addressed return when main becomes busy during attach", async () => {
    const { service, transport, notify } = setup();
    const attached = deferred<typeof lease>();
    transport.attach.mockReturnValueOnce(attached.promise);
    const prior = service.getSnapshot();
    let ready = true;
    const notice = "e".repeat(32);
    const received = service.acceptReturn(notice, () => ready);
    await vi.waitFor(() => expect(transport.attach).toHaveBeenCalledOnce());
    ready = false;
    attached.resolve(lease);
    await expect(received).resolves.toEqual([]);
    expect(transport.declineReturn).toHaveBeenCalledExactlyOnceWith(lease, notice);
    expect(transport.acceptReturn).not.toHaveBeenCalled();
    expect(notify).not.toHaveBeenCalled();
    expect(service.getSnapshot()).toBe(prior);
  });

  it("appends returned references to main without disturbing live files or trusting event contents", async () => {
    const { service, transport } = setup();
    const original = preview("c", 2, "c.html");
    transport.snapshot.mockResolvedValue([original]);
    await service.synchronize();
    const initial = service.getSnapshot();
    await expect(service.returnToMain(initial, ["c"])).rejects.toMatchObject({ detailId: "transfer-source" });
    await expect(service.acceptReturn("c.html")).rejects.toMatchObject({ detailId: "transfer-notice" });
    expect(transport.acceptReturn).not.toHaveBeenCalled();
    for (const bad of [
      { documents: pending, activeId: "other" },
      { documents: [{ ...pending[1], token: "secret" }], activeId: "a" },
      { documents: [{ ...pending[0], id: "c" }], activeId: "c" },
    ]) {
      transport.acceptReturn.mockResolvedValueOnce(bad);
      await expect(service.acceptReturn("a".repeat(32))).rejects.toMatchObject({ code: "STALE_OWNER" });
      expect(service.getSnapshot()).toBe(initial);
    }
    transport.acceptReturn.mockResolvedValueOnce({ documents: pending, activeId: "a" });
    await expect(service.acceptReturn("c".repeat(32))).resolves.toEqual(pending);
    expect(transport.acceptReturn).toHaveBeenLastCalledWith(lease, "c".repeat(32));
    expect(orderedHtmlReferences(service.getSnapshot())).toEqual([original, ...pending]);
    expect(service.getSnapshot().activeId).toBe("a");
    expect(transport.open).not.toHaveBeenCalled();
    expect(transport.reopen).not.toHaveBeenCalled();
    transport.pending.mockResolvedValue(pending);
    await service.synchronize();
    expect(orderedHtmlReferences(service.getSnapshot())).toEqual([original, ...pending]);
    expect(service.getSnapshot().activeId).toBe("a");
  });

  it("preserves reference order and cannot activate a frame until a fresh open or focus", async () => {
    const { service, transport } = setup();
    transport.attach.mockResolvedValueOnce({ label, instance: "target" });
    transport.receiveDetach.mockResolvedValueOnce({ documents: pending, activeId: "a" });
    await service.receiveDetach(label);
    expect(service.getSnapshot()).toMatchObject({ documents: [], pending, activeId: "a" });
    expect(orderedHtmlReferences(service.getSnapshot())).toEqual(pending);
    expect(transport.snapshot).not.toHaveBeenCalled();
    expect(transport.open).not.toHaveBeenCalled();
    expect(transport.reload).not.toHaveBeenCalled();
    await expect(service.reload(pending[0])).rejects.toMatchObject({ code: "STALE_OWNER" });
    transport.reopen.mockResolvedValueOnce(preview("a", 5));
    await service.reopen(pending[1]);
    expect(orderedHtmlReferences(service.getSnapshot()).map(d => d.id)).toEqual(["b", "a"]);
    expect(service.getSnapshot().documents).toEqual([preview("a", 5)]);
    expect(service.getSnapshot().pending).toEqual([pending[0]]);
    transport.acceptFocus.mockResolvedValueOnce(preview("b", 6, "b.htm"));
    await service.acceptFocus("a".repeat(32));
    expect(service.getSnapshot()).toEqual({ documents: [preview("b", 6, "b.htm"), preview("a", 5)], activeId: "b" });
    await expect(service.reopen(pending[1])).rejects.toMatchObject({ code: "STALE_OWNER" });
    expect(transport.reopen).toHaveBeenCalledTimes(1);
  });

  it("closes an unopened entry without activating the other pending reference", async () => {
    const { service, transport } = setup();
    transport.attach.mockResolvedValueOnce({ label, instance: "target" });
    transport.receiveDetach.mockResolvedValueOnce({ documents: pending, activeId: "b" });
    await service.receiveDetach(label);
    await service.close(pending[0]);
    expect(service.getSnapshot()).toMatchObject({ pending: [pending[1]], activeId: "a", documents: [] });
    await service.close(pending[1]);
    expect(service.getSnapshot()).toEqual({ documents: [], activeId: null });
    expect(transport.open).not.toHaveBeenCalled();
    expect(transport.reopen).not.toHaveBeenCalled();
  });

  it("rejects unknown target windows, duplicate references and capabilities in transfer metadata", async () => {
    for (const group of [
      { documents: [pending[1], pending[1]], activeId: "a" },
      { documents: [preview()], activeId: "a" },
      { documents: pending, activeId: "missing" },
    ]) {
      const { service, transport } = setup();
      transport.attach.mockResolvedValueOnce({ label, instance: "target" });
      await expect(service.receiveDetach(label + "x")).rejects.toMatchObject({ code: "STALE_OWNER" });
      expect(transport.receiveDetach).not.toHaveBeenCalled();
      transport.receiveDetach.mockResolvedValueOnce(group);
      await expect(service.receiveDetach(label)).rejects.toMatchObject({ code: "STALE_OWNER" });
      expect(service.getSnapshot()).toEqual({ documents: [], activeId: null });
      expect(transport.reopen).not.toHaveBeenCalled();
    }
  });
});

describe("Core preview lease and generation changes", () => {
  it("requires an advancing generation and rotated bearer, and fences old close requests", async () => {
    const { service, transport } = setup();
    await service.open(request);
    const prior = service.getSnapshot();
    transport.reload.mockResolvedValueOnce({ ...preview(), generation: 2 });
    await expect(service.reload(preview())).rejects.toMatchObject({ code: "STALE_OWNER" });
    expect(service.getSnapshot()).toBe(prior);
    const reload = service.reload(preview());
    const close = service.close(preview());
    await reload;
    await expect(close).rejects.toMatchObject({ code: "STALE_OWNER" });
    expect(transport.close).not.toHaveBeenCalled();
    expect(service.getSnapshot().documents).toEqual([preview("a", 2)]);
    await service.close(preview("a", 2));
    expect(transport.close).toHaveBeenCalledWith(lease, preview("a", 2));
    expect(service.getSnapshot()).toEqual({ documents: [], activeId: null });
  });

  it("keeps the selected neighbor and preserves tab order after a policy snapshot", async () => {
    const { service, transport } = setup();
    const second = preview("b", 2, "second.html");
    const third = preview("c", 4, "third.html");
    transport.snapshot.mockResolvedValueOnce([preview(), second]);
    await service.synchronize();
    expect(service.activate("missing")).toBe(false);
    expect(service.activate("b")).toBe(true);
    transport.snapshot.mockResolvedValueOnce([second, preview("a", 3), third]);
    await service.synchronize();
    expect(service.getSnapshot()).toEqual({ documents: [preview("a", 3), second, third], activeId: "b" });
    transport.close.mockRejectedValueOnce({ code: "UNAVAILABLE", retryable: true });
    await expect(service.close(second)).rejects.toMatchObject({ code: "UNAVAILABLE" });
    expect(service.getSnapshot().activeId).toBe("b");
    await service.close(second);
    expect(service.getSnapshot()).toEqual({ documents: [preview("a", 3), third], activeId: "c" });
    await service.close(third);
    expect(service.getSnapshot().activeId).toBe("a");
  });

  it("rejects stale and duplicate snapshots atomically", async () => {
    const { service, transport } = setup();
    transport.snapshot.mockResolvedValueOnce([preview("a", 3)]);
    await service.synchronize();
    const prior = service.getSnapshot();
    for (const documents of [
      [preview("a", 3), preview("a", 3)], [preview()], [{ ...preview(), generation: 3 }],
      [{ ...preview("a", 3), allowScripts: true }], [{ ...preview("a", 3), generation: 4 }],
    ]) {
      transport.snapshot.mockResolvedValueOnce(documents);
      await expect(service.synchronize()).rejects.toMatchObject({ code: "STALE_OWNER" });
      expect(service.getSnapshot()).toBe(prior);
    }
  });

  it("cannot publish a pending attach or queued request after a profile switch", async () => {
    const { service, transport } = setup();
    const old = deferred<typeof lease>();
    transport.attach.mockReturnValueOnce(old.promise);
    const opening = service.open(request);
    const queued = service.open(request);
    await vi.waitFor(() => expect(transport.attach).toHaveBeenCalledTimes(1));
    service.invalidate();
    const fresh = { label: "main", instance: "fresh" };
    transport.attach.mockResolvedValueOnce(fresh);
    await expect(service.open(request)).resolves.toMatchObject({ kind: "opened" });
    old.resolve(lease);
    expect(await opening).toEqual({ kind: "stale" });
    expect(await queued).toEqual({ kind: "stale" });
    expect(transport.grant).toHaveBeenCalledTimes(1);
    expect(transport.grant.mock.calls[0][0]).toEqual(fresh);
    expect(service.getSnapshot()).toEqual({ documents: [preview()], activeId: "a" });
  });

  it("never closes or replaces a new lease when the old owner finishes after native invalidation", async () => {
    const { service, transport } = setup();
    const old = deferred<LocalHtmlReceipt>();
    transport.open.mockReturnValueOnce(old.promise);
    const opening = service.open(request);
    await vi.waitFor(() => expect(transport.open).toHaveBeenCalled());
    service.invalidate();
    transport.attach.mockResolvedValueOnce({ label: "main", instance: "fresh" });
    transport.open.mockResolvedValueOnce({ kind: "opened", preview: preview("b", 4) });
    await service.open(request);
    transport.close.mockRejectedValueOnce({ code: "STALE_OWNER", detailId: "preview-window" });
    old.resolve({ kind: "opened", preview: preview() });
    expect(await opening).toEqual({ kind: "stale" });
    expect(transport.close).toHaveBeenCalledWith(lease, preview());
    expect(service.getSnapshot()).toEqual({ documents: [preview("b", 4)], activeId: "b" });
  });

  it("drops revoked sessions immediately and only reattaches for an explicit request", async () => {
    const { service, transport } = setup();
    await service.open(request);
    transport.reload.mockRejectedValueOnce({ code: "STALE_OWNER", detailId: "preview-window" });
    await expect(service.reload(preview())).rejects.toMatchObject({ code: "STALE_OWNER" });
    expect(service.getSnapshot()).toEqual({ documents: [], activeId: null });
    expect(transport.attach).toHaveBeenCalledTimes(1);
    await service.open(request);
    expect(transport.attach).toHaveBeenCalledTimes(2);
  });
});

describe("Live local HTML access revocation", () => {
  const allowed = { ...preview(), allowNetwork: true, allowScripts: true, allowResources: true };
  const restricted = { ...preview("a", 2), allowNetwork: false, allowScripts: true, allowResources: false };

  async function opened() {
    const harness = setup();
    harness.transport.open.mockResolvedValueOnce({ kind: "opened", preview: allowed });
    await harness.service.open(request);
    return harness;
  }

  it("hides the old frame while native checks the lease and replaces only the originally opened tab", async () => {
    const { service, transport } = await opened();
    const pending = deferred<LocalHtmlPreview[]>();
    transport.snapshot.mockReturnValueOnce(pending.promise);
    const updating = service.refreshAccess(true);
    expect(service.getSnapshot().accessRefresh).toBe("checking");
    pending.resolve([preview("unrelated"), restricted]);
    await updating;
    expect(transport.snapshot).toHaveBeenCalledExactlyOnceWith(lease);
    expect(service.getSnapshot()).toEqual({ activeId: "a", documents: [restricted] });
    expect(transport.reload).not.toHaveBeenCalled();
  });

  it.each([
    [], [preview("b", 2)], [restricted, restricted],
    [{ ...allowed, allowNetwork: false }], [{ ...restricted, token: allowed.token, url: allowed.url }],
    [preview("a", 2, "another.html")], [{ ...restricted, allowNetwork: "true" }],
  ].map((documents) => ({ documents })))("leaves the iframe retired on bad, stale or ambiguous revocation snapshots %#", async ({ documents }) => {
    const { service, transport } = await opened();
    transport.snapshot.mockResolvedValueOnce(documents as LocalHtmlPreview[]);
    await service.refreshAccess(true);
    expect(service.getSnapshot()).toEqual({ accessRefresh: "failed", activeId: "a", documents: [allowed] });
    transport.snapshot.mockResolvedValueOnce([restricted]);
    await service.refreshAccess();
    expect(service.getSnapshot()).toEqual({ activeId: "a", documents: [restricted] });
  });

  it("continues to suppress a revoked frame on read failure until a later focus check succeeds", async () => {
    const { service, transport } = await opened();
    transport.snapshot.mockRejectedValueOnce(new Error("missing lease")).mockRejectedValueOnce(new Error("locked"));
    await service.refreshAccess(true);
    expect(service.getSnapshot().accessRefresh).toBe("failed");
    await service.refreshAccess();
    expect(service.getSnapshot().accessRefresh).toBe("failed");
    transport.snapshot.mockResolvedValueOnce([restricted]);
    await service.refreshAccess();
    expect(service.getSnapshot()).toEqual({ activeId: "a", documents: [restricted] });
  });
});
