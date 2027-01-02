import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LocalHtmlGrant, LocalHtmlLease, LocalHtmlPreview, LocalHtmlReceipt, LocalHtmlReference } from "../../lib/ipc/localHtml";
import { vfsReadBytes } from "../localVfs";
import { cancelOfflineGrant, invokeOfflineViewer, resetOfflineViewer } from "./viewerLocalHtml";
import { invokeVault } from "./vault";

const files = vi.hoisted(() => new Map<string, Uint8Array>());
vi.mock("../localVfs", () => ({
  VFS_ROOT: "/preview",
  parentOf: (path: string) => path.slice(0, path.lastIndexOf("/")),
  vfsStat: vi.fn(async (path: string) => {
    const bytes = files.get(path);
    if (!bytes) throw new Error("Not found");
    return { name: path.split("/").pop(), size: bytes.length, path, mtime: 1, fileType: "file" };
  }),
  vfsReadBytes: vi.fn(async (path: string) => {
    const bytes = files.get(path);
    if (!bytes) throw new Error("Not found");
    return bytes.slice().buffer;
  }),
}));

const path = "/preview/docs/page.htm";
const source = '<style>@import "app.css";</style><img src="pixel.png"><script src="app.js"></script><p>Demo</p>';
const put = (key: string, text: string) => files.set(key, new TextEncoder().encode(text));
const authority = { locked: () => false, ownsTemp: (_: string) => false };
let instance: string;
const blobs: Blob[] = [];
const send = <T = unknown>(op: string, args = {}) => invokeOfflineViewer({ op, instance, ...args }, authority) as Promise<T>;
const attach = () => invokeOfflineViewer({ op: "attach" }, authority) as Promise<LocalHtmlLease>;
const grant = (extra = {}) => send<LocalHtmlGrant>("grant", { path, requestId: "r", source: "workspace", ...extra });
const consume = (grantId: string, extra = {}) => send<LocalHtmlReceipt>("open", { grantId, requestId: "r", ...extra });
const snapshot = () => send<LocalHtmlPreview[]>("snapshot");
const version = ({ id, generation }: LocalHtmlPreview) => ({ id, generation });
async function open(extra = {}) {
  const result = await consume((await grant(extra)).grantId);
  if (result.kind === "elsewhere") throw new Error("Missing local owner");
  return result;
}

async function html(index: number) {
  const text = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = reject;
    reader.readAsText(blobs[index]);
  });
  return new DOMParser().parseFromString(text, "text/html");
}

beforeEach(async () => {
  vi.clearAllMocks();
  blobs.length = 0;
  files.clear();
  localStorage.clear();
  put(path, source);
  put("/preview/docs/app.css", "p{color:red}");
  put("/preview/docs/pixel.png", "asset");
  put("/preview/docs/app.js", "console.log('author')");
  vi.spyOn(URL, "createObjectURL").mockImplementation(blob => "blob:http://localhost/" + blobs.push(blob as Blob));
  vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  instance = (await attach()).instance;
});

afterEach(() => {
  resetOfflineViewer();
  vi.restoreAllMocks();
  vi.useRealTimers();
  localStorage.clear();
});

describe("offline VFS authority and resource lifetime", () => {
  it("consumes an existing-only request once, reuses the exact local owner and rejects a changed file", async () => {
    const lookup = (grantId: string, extra = {}) => send("reuse", { grantId, requestId: "r", ...extra });
    const select = async () => (await grant({ source: "local" })).grantId;
    const first = await select();
    await expect(lookup(first, { requestId: "wrong" })).rejects.toMatchObject({ detailId: "grant-request" });
    await expect(lookup(first)).resolves.toEqual({ kind: "unowned" });
    await expect(consume(first)).rejects.toMatchObject({ detailId: "grant-unknown" });
    expect(blobs).toHaveLength(0);
    expect(await snapshot()).toEqual([]);
    const { preview } = await open({ source: "local" });
    await expect(lookup(await select())).resolves.toEqual({ kind: "reused", preview });
    expect(blobs).toHaveLength(1);
    const pending = await select();
    put(path, "changed since selection");
    await expect(lookup(pending)).rejects.toMatchObject({ code: "SOURCE_CHANGED" });
    await expect(lookup(await select())).rejects.toMatchObject({ code: "SOURCE_CHANGED" });
    expect(await snapshot()).toEqual([preview]);
  });

  it("fails closed on a malformed Settings sample and permits a fresh inspection after repair", async () => {
    const key = "taomni.preview.mail-html-permission.v1";
    localStorage.setItem(key, JSON.stringify({ invalid: true }));
    await expect(send("mailPermission")).rejects.toMatchObject({ detailId: "mail-permission-storage" });
    await expect(send("revokeMail", { revision: "stale" })).rejects.toMatchObject({ detailId: "mail-permission-storage" });
    expect(localStorage.getItem(key)).toBe('{"invalid":true}');
    localStorage.setItem(key, JSON.stringify("session"));
    expect(await send("mailPermission")).toMatchObject({ scope: "session" });
  });

  it("can withdraw a browser sample without authorizing any real or virtual file or modifying legacy grants", async () => {
    const key = "taomni.preview.mail-html-permission.v1";
    const legacy = "taomni.browser.preview.module-grants.v1";
    localStorage.setItem(legacy, "[{}]");
    const empty = await send<{ scope: unknown; revision: string }>("mailPermission");
    expect(empty.scope).toBeNull();
    localStorage.setItem(key, JSON.stringify("persistent"));
    const sample = await send<{ scope: unknown; revision: string }>("mailPermission");
    expect(sample.scope).toBe("persistent");
    await expect(send("revokeMail", { revision: empty.revision })).rejects.toMatchObject({ code: "STALE_OWNER" });
    await expect(send("reviewMail", { path, requestId: "review", language: "en" }))
      .rejects.toMatchObject({ detailId: "mail-registration" });
    expect(await snapshot()).toEqual([]);
    await send("revokeMail", { revision: sample.revision });
    expect(localStorage.getItem(key)).toBeNull();
    expect(localStorage.getItem(legacy)).toBe("[{}]");
    expect(await send("mailPermission")).toMatchObject({ scope: null, active: false, pending: false });
  });

  it("never turns a virtual Mail reservation or a legacy decision into a signed review", async () => {
    const permission = await send<{ revision: string }>("mailPermission");
    expect(permission).toEqual({ revision: expect.any(String), scope: null, pending: false, active: false });
    const review = { op: "reviewMail", instance, path, requestId: "mail", language: "zh" };
    const reservation = { ...authority, ownsTemp: () => true, isMail: () => true };
    await expect(invokeOfflineViewer(review, reservation)).rejects.toMatchObject({ detailId: "mail-registration" });
    for (const field of ["allow", "scope", "legacy", "profile", "identity", "readOnlyReason"]) {
      await expect(invokeOfflineViewer({ ...review, [field]: "extra" }, reservation))
        .rejects.toMatchObject({ detailId: "invalid-operation" });
    }
    await expect(send("reopenMail", { id: "d", generation: 1 })).rejects.toMatchObject({ detailId: "mail-transfer-required" });
    await expect(send("revokeMail", { revision: "other" })).rejects.toMatchObject({ detailId: "mail-permission-changed" });
    await expect(send("revokeMail", { revision: permission.revision })).resolves.toBeNull();
    await expect(send("revokeMail", { revision: permission.revision })).rejects.toMatchObject({ code: "STALE_OWNER" });
    expect(await snapshot()).toEqual([]);
    expect(blobs).toHaveLength(0);
  });

  it("rejects extra authority, direct Mail access, invalid paths and stale window labels", async () => {
    for (const extra of [{ allowScripts: true }, { project: "/preview" }, { owner: "main" }, { allowNetwork: true }]) {
      await expect(grant(extra)).rejects.toMatchObject({ code: "POLICY_DENIED", detailId: "invalid-operation" });
    }
    await expect(grant({ source: "mail-attachment" })).rejects.toMatchObject({ detailId: "attachment-handoff-only" });
    await expect(grant({ source: "remote-temp" })).rejects.toMatchObject({ detailId: "temp-not-owned" });
    await expect(grant({ path: "/preview/docs/../private.htm" })).rejects.toMatchObject({ detailId: "invalid-path" });
    await expect(grant({ path: "/preview/docs/app.js" })).rejects.toMatchObject({ code: "UNSUPPORTED" });
    await expect(grant({ requestId: "x".repeat(129) })).rejects.toMatchObject({ detailId: "invalid-request" });
    await expect(grant({ instance: "foreign" })).rejects.toMatchObject({ detailId: "preview-window" });
    expect(vfsReadBytes).not.toHaveBeenCalled();
  });

  it("bounds a grant by request, cancellation, expiry and the actual VFS bytes", async () => {
    vi.useFakeTimers();
    const original = await grant();
    await expect(consume(original.grantId, { requestId: "wrong" })).rejects.toMatchObject({ detailId: "grant-request" });
    cancelOfflineGrant(original.grantId);
    cancelOfflineGrant(original.grantId);
    await expect(consume(original.grantId)).rejects.toMatchObject({ detailId: "grant-unknown" });
    const expired = await grant();
    vi.advanceTimersByTime(60_000);
    await expect(consume(expired.grantId)).rejects.toMatchObject({ detailId: "grant-expired" });
    const pending = await grant();
    put(path, source.replace("Demo", "Same"));
    await expect(consume(pending.grantId)).rejects.toMatchObject({ code: "SOURCE_CHANGED" });
    await expect(consume(pending.grantId)).rejects.toMatchObject({ detailId: "grant-unknown" });
    expect(await snapshot()).toEqual([]);
    expect(URL.createObjectURL).not.toHaveBeenCalled();
  });

  it("loads local CSS and PNG only, retains identity on repeated opens and releases the old URL on reload", async () => {
    const first = await open();
    expect(first.kind).toBe("opened");
    expect(first.preview.allowScripts).toBe(false);
    const page = await html(0);
    expect(page.querySelector("style")?.textContent).toContain("p{color:red}");
    expect(page.querySelector("img")?.getAttribute("src")).toMatch(/^data:image\/png;base64,/);
    expect(page.querySelector("meta")?.content).toContain("connect-src 'none'");
    expect(page.scripts).toHaveLength(1);
    expect(page.scripts[0].textContent).toContain(first.preview.token);
    expect(await open()).toEqual({ kind: "reused", preview: first.preview });
    await expect(open({ readOnlyReason: "other" })).rejects.toMatchObject({ detailId: "conflicting-read-only-grant" });
    expect(URL.createObjectURL).toHaveBeenCalledTimes(1);
    put(path, "New content");
    await expect(open()).rejects.toMatchObject({ code: "SOURCE_CHANGED" });
    const next = await send<LocalHtmlPreview>("reload", version(first.preview));
    expect(next.id).toBe(first.preview.id);
    expect(next.generation).toBeGreaterThan(first.preview.generation);
    expect(next.token).not.toBe(first.preview.token);
    expect((await html(1)).body.textContent).toContain("New content");
    expect(URL.revokeObjectURL).toHaveBeenCalledWith(first.preview.url);
    await expect(send("close", version(first.preview))).rejects.toMatchObject({ detailId: "preview-generation" });
    expect(await snapshot()).toEqual([next]);
    await send("close", version(next));
    expect(await snapshot()).toEqual([]);
    expect(URL.revokeObjectURL).toHaveBeenLastCalledWith(next.url);
  });

  it("never loads a temporary copy's siblings or promotes it to an ordinary file", async () => {
    vi.spyOn(authority, "ownsTemp").mockImplementation(target => target === path);
    await expect(grant()).rejects.toMatchObject({ detailId: "temp-source-required" });
    const { preview } = await open({ source: "remote-temp" });
    expect(preview.readOnlyReason).toBe("remote-temp");
    expect(vi.mocked(vfsReadBytes).mock.calls.every(([key]) => key === path)).toBe(true);
    const page = await html(0);
    expect(page.querySelector("img")?.hasAttribute("src")).toBe(false);
    expect(page.querySelector("style")?.textContent).not.toContain("color:red");
  });

  it("cannot use a delayed open to adopt a later generation of the same source", async () => {
    const first = await open();
    const pending = await grant();
    const next = await send<LocalHtmlPreview>("reload", version(first.preview));
    await expect(consume(pending.grantId)).rejects.toMatchObject({
      code: "STALE_OWNER", detailId: "grant-unknown",
    });
    await expect(consume(pending.grantId)).rejects.toMatchObject({ detailId: "grant-unknown" });
    expect(await snapshot()).toEqual([next]);
    expect(await open()).toEqual({ kind: "reused", preview: next });
  });

  it.each(["grant", "open"])("a close during the %s read cannot bring a file back", async phase => {
    const { preview } = await open();
    const pending = await grant();
    const untouched = await grant({ source: "local" });
    let complete!: (value: ArrayBuffer) => void;
    const reads = vi.mocked(vfsReadBytes);
    reads.mockImplementationOnce(() => new Promise<ArrayBuffer>(resolve => { complete = resolve; }));
    const reading = phase === "grant" ? grant() : consume(pending.grantId);
    await vi.waitFor(() => expect(complete).toBeDefined());
    await send("close", version(preview));
    complete(files.get(path)!.slice().buffer);
    await expect(reading).rejects.toMatchObject({ code: "STALE_OWNER", detailId: "preview-generation" });
    expect(await snapshot()).toEqual([]);
    expect(await consume(untouched.grantId)).toMatchObject({ kind: "opened", preview: { source: "local" } });
    expect(URL.createObjectURL).toHaveBeenCalledTimes(2);
  });

  it("preserves the first generation on a failed reload and revokes abandoned blobs", async () => {
    const { preview } = await open();
    vi.mocked(URL.createObjectURL).mockImplementationOnce(() => {
      put(path, "changed while composing");
      return "blob:http://localhost/unpublished";
    });
    await expect(send("reload", version(preview))).rejects.toMatchObject({ code: "SOURCE_CHANGED" });
    expect(URL.revokeObjectURL).toHaveBeenCalledTimes(1);
    expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:http://localhost/unpublished");
    expect(await snapshot()).toEqual([preview]);
    files.delete(path);
    await expect(send("reload", version(preview))).rejects.toMatchObject({ code: "NOT_FOUND" });
    expect(await snapshot()).toEqual([preview]);
  });

  it("coalesces concurrent grants without leaking their duplicate blob", async () => {
    const [a, b] = await Promise.all([open(), open()]);
    expect([a.kind, b.kind].sort()).toEqual(["opened", "reused"]);
    expect(a.preview).toEqual(b.preview);
    expect(await snapshot()).toEqual([a.preview]);
    expect(vi.mocked(URL.createObjectURL).mock.calls.length - vi.mocked(URL.revokeObjectURL).mock.calls.length).toBe(1);
    expect(URL.revokeObjectURL).not.toHaveBeenCalledWith(a.preview.url);
  });

  it("validates all versions before revoking the first URL of a batch", async () => {
    const first = (await open()).preview;
    const second = (await open({ source: "local" })).preview;
    for (const documents of [
      [version(first), { ...version(second), generation: first.generation }],
      [version(first), version(first)], [version(first), second], [],
    ]) {
      await expect(send("closeMany", { documents })).rejects.toBeDefined();
      expect(await snapshot()).toEqual([first, second]);
      expect(URL.revokeObjectURL).not.toHaveBeenCalled();
    }
    await send("closeMany", { documents: [version(first), version(second)] });
    expect(await snapshot()).toEqual([]);
    expect(URL.revokeObjectURL).toHaveBeenCalledTimes(2);
  });

  it("revokes all grants and documents on vault lock, including an in-flight reload", async () => {
    await invokeVault("vault_init", { masterPassword: "fixture" });
    const { preview } = await open();
    const saved = await grant();
    vi.mocked(URL.createObjectURL).mockImplementationOnce(() => {
      void invokeVault("vault_lock");
      return "blob:http://localhost/pending";
    });
    await expect(send("reload", version(preview))).rejects.toMatchObject({ detailId: "preview-window" });
    expect(URL.revokeObjectURL).toHaveBeenCalledWith(preview.url);
    expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:http://localhost/pending");
    await expect(snapshot()).rejects.toMatchObject({ detailId: "preview-window" });
    await invokeVault("vault_unlock", { masterPassword: "fixture" });
    const next = await attach();
    expect(next.instance).not.toBe(instance);
    instance = next.instance;
    expect(await snapshot()).toEqual([]);
    await expect(consume(saved.grantId)).rejects.toMatchObject({ detailId: "grant-unknown" });
  });

  it("keeps a path-only reference through repeated locks and accepts a new explicit open only", async () => {
    await invokeVault("vault_init", { masterPassword: "fixture" });
    const { preview } = await open();
    const before = vi.mocked(vfsReadBytes).mock.calls.length;
    const locked = { ...authority, locked: () => true };
    await invokeVault("vault_lock");
    for (const op of ["pending", "attach", "snapshot"]) {
      await expect(invokeOfflineViewer(op === "attach" ? { op } : { op, instance }, locked))
        .rejects.toMatchObject({ detailId: "preview-locked" });
    }
    await invokeVault("vault_unlock", { masterPassword: "fixture" });
    instance = (await attach()).instance;
    const [ref] = await send<LocalHtmlReference[]>("pending");
    expect(ref).toEqual({ id: preview.id, generation: expect.any(Number), path,
      name: "page.htm", source: "workspace", readOnlyReason: null });
    expect(ref.generation).toBeGreaterThan(preview.generation);
    expect(await snapshot()).toEqual([]);
    expect(vfsReadBytes).toHaveBeenCalledTimes(before);
    expect(URL.revokeObjectURL).toHaveBeenCalledWith(preview.url);
    await expect(send("reopen", { ...version(preview), requestId: "late" })).rejects.toMatchObject({ code: "STALE_OWNER" });
    await expect(send("reopen", { ...ref, requestId: "with-path" })).rejects.toMatchObject({ detailId: "invalid-operation" });
    expect(vfsReadBytes).toHaveBeenCalledTimes(before);
    const next = await send<LocalHtmlPreview>("reopen", { id: ref.id, generation: ref.generation, requestId: "new" });
    expect(next.id).toBe(preview.id);
    expect(next.generation).toBeGreaterThan(ref.generation);
    expect(next.token).not.toBe(preview.token);
    expect(next.url).not.toBe(preview.url);
    expect(await send("pending")).toEqual([]);
    expect(await snapshot()).toEqual([next]);
  });

  it("refuses changed authority, never revives a temporary file and closes mixed references atomically", async () => {
    await invokeVault("vault_init", { masterPassword: "fixture" });
    const { preview } = await open({ readOnlyReason: "restricted" });
    const tempOwner = { ...authority, ownsTemp: (file: string) => file === "/preview/temp.html" };
    put("/preview/temp.html", "<p>temporary</p>");
    const grant = await invokeOfflineViewer({ op: "grant", instance, path: "/preview/temp.html",
      source: "remote-temp", requestId: "temporary" }, tempOwner) as LocalHtmlGrant;
    await invokeOfflineViewer({ op: "open", instance, grantId: grant.grantId, requestId: "temporary" }, tempOwner);
    await invokeVault("vault_lock");
    await invokeVault("vault_unlock", { masterPassword: "fixture" });
    instance = (await attach()).instance;
    const refs = await send<LocalHtmlReference[]>("pending");
    expect(refs).toHaveLength(1);
    const ref = refs[0];
    expect(ref).toMatchObject({ id: preview.id, readOnlyReason: "restricted", path });
    await expect(open()).rejects.toMatchObject({ detailId: "conflicting-read-only-grant" });
    const { preview: live } = await open({ source: "local" });
    await expect(send("closeMany", { documents: [version(live), version(preview)] })).rejects.toMatchObject({ code: "STALE_OWNER" });
    expect(await snapshot()).toEqual([live]);
    expect(await send("pending")).toEqual(refs);
    await send("closeMany", { documents: [version(live), { id: ref.id, generation: ref.generation }] });
    expect(await snapshot()).toEqual([]);
    expect(await send("pending")).toEqual([]);
  });
});

describe("Browser QA local document access", () => {
  const key = "taomni.core.localHtmlAccess.v1";
  const all = { resources: true, scripts: true, network: true };
  const off = { resources: false, scripts: false, network: false };
  const persist = (revision: number, access: typeof all) => {
    localStorage.setItem(key, JSON.stringify({ revision, access }));
  };

  it("defaults to all three rights for a selected file, revokes old blobs and waits for reload before granting", async () => {
    const { preview } = await open({ source: "local" });
    expect(preview).toMatchObject({ allowNetwork: true, allowScripts: true, allowResources: true });
    expect((await html(0)).body.textContent).toContain("Demo");
    persist(1, { ...all, network: false });
    const [offline] = await snapshot();
    expect(offline).toMatchObject({ id: preview.id, allowNetwork: false, allowScripts: true, allowResources: true });
    expect(offline.generation).toBeGreaterThan(preview.generation);
    expect(offline.token).not.toBe(preview.token);
    expect(URL.revokeObjectURL).toHaveBeenCalledExactlyOnceWith(preview.url);
    await expect(send("reload", version(preview))).rejects.toMatchObject({ code: "STALE_OWNER" });
    persist(2, { ...off, network: true });
    const [inert] = await snapshot();
    expect(inert).toMatchObject({ id: preview.id, allowNetwork: false, allowScripts: false, allowResources: false });
    expect(URL.revokeObjectURL).toHaveBeenLastCalledWith(offline.url);
    persist(3, all);
    expect(await snapshot()).toEqual([inert]);
    const reloaded = await send<LocalHtmlPreview>("reload", version(inert));
    expect(reloaded).toMatchObject({ id: preview.id, allowNetwork: true, allowScripts: true, allowResources: true });
    expect(reloaded.token).not.toBe(inert.token);
    expect(URL.revokeObjectURL).toHaveBeenLastCalledWith(inert.url);
  });

  it("does not apply selected-file choices to workspace documents and fails closed on corrupt settings", async () => {
    const { preview } = await open();
    expect(preview).toMatchObject({ source: "workspace", allowNetwork: false, allowScripts: false, allowResources: true });
    persist(1, off);
    expect(await snapshot()).toEqual([preview]);
    localStorage.setItem(key, JSON.stringify({ revision: 2, access: { ...all, network: "yes" } }));
    await expect(open({ source: "local" })).rejects.toThrow("DOCUMENT_POLICY_STORAGE");
    expect(await snapshot()).toEqual([preview]);
  });
});
