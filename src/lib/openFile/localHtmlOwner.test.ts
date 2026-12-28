import { describe, expect, it, vi } from "vitest";
import type { LocalHtmlGrant, LocalHtmlPreview, LocalHtmlReceipt, LocalHtmlTransport } from "../ipc/localHtml";
import { LocalHtmlOwner, localPreviewFailure } from "./localHtmlOwner";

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
    snapshot: vi.fn<LocalHtmlTransport["snapshot"]>().mockResolvedValue([]),
    reload: vi.fn<LocalHtmlTransport["reload"]>().mockResolvedValue(preview("a", 2)),
    close: vi.fn<LocalHtmlTransport["close"]>().mockResolvedValue(undefined),
    revoke: vi.fn<LocalHtmlTransport["revoke"]>().mockResolvedValue(undefined),
  };
  const service = new LocalHtmlOwner(transport);
  const notify = vi.fn();
  const unsubscribe = service.subscribe(notify);
  return { service, transport, notify, unsubscribe };
}

describe("Core offline local HTML transactions", () => {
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
