import { describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { localHtmlTransport as transport } from "./localHtml";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

describe("offline preview IPC", () => {
  it("submits only an attachment review or exact reactivation, never a renderer's choice, policy or owner", async () => {
    vi.mocked(invoke).mockClear();
    document.documentElement.lang = "zh-CN";
    try {
      const lease = { label: "plugin-mail", instance: "instance" };
      const file = { source: "mail-attachment" as const, requestId: "mail-request", path: "/input/report.htm",
        readOnlyReason: "not authorized", scope: "persistent", identity: "legacy", allowScripts: true };
      await transport.grant(lease, file);
      const old = { ...file, id: "document", generation: 9 };
      await transport.reopen(lease, old, "fresh");
      expect(vi.mocked(invoke).mock.calls).toEqual([
        ["viewer_local_html", { request: { op: "reviewMail", instance: "instance", path: file.path, requestId: file.requestId, language: "zh" } }],
        ["viewer_local_html", { request: { op: "reopenMail", instance: "instance", id: "document", generation: 9 } }],
      ]);
    } finally {
      document.documentElement.lang = "";
      vi.mocked(invoke).mockClear();
    }
  });

  it("returns only versioned references and accepts the one-use notice in the receiving window", async () => {
    vi.mocked(invoke).mockClear();
    const child = { label: "html-preview-child", instance: "outside" };
    const doc = { id: "first", generation: 7, path: "private", url: "private", token: "private" };
    await transport.returnToMain(child, [doc], doc.id);
    await transport.acceptReturn({ label: "main", instance: "inside" }, "notice");
    await transport.declineReturn({ label: "main", instance: "inside" }, "next");
    expect(vi.mocked(invoke).mock.calls).toEqual([
      ["viewer_local_html", { request: { op: "returnToMain", instance: "outside",
        activeId: "first", documents: [{ id: "first", generation: 7 }] } }],
      ["viewer_local_html", { request: { op: "acceptReturn", instance: "inside", notice: "notice" } }],
      ["viewer_local_html", { request: { op: "declineReturn", instance: "inside", notice: "next" } }],
    ]);
    vi.mocked(invoke).mockClear();
  });

  it("sends only the native operation, instance and its narrow inputs", async () => {
    const lease = { label: "another-window", instance: "one" };
    const selection = {
      requestId: "r1", source: "local" as const, path: "/report.html", allowNetwork: true,
      allowScripts: true, project: "/home", ownerWindow: "other", workspaceId: "ws",
    };
    const version = { id: "doc", generation: 8, token: "private", url: "private", instance: "other" };
    await transport.attach();
    await transport.grant(lease, selection);
    await transport.grant(lease, { ...selection, readOnlyReason: "read-only" });
    await transport.open(lease, "grant", "r1");
    await transport.open(lease, "selection", "r3", "existing");
    await transport.focus(lease, "grant", "r1");
    await transport.cancelFocus(lease, "grant", "r1");
    await transport.acceptFocus(lease, "nonce");
    await transport.detach(lease, [version], version.id);
    await transport.receiveDetach(lease);
    await transport.pending(lease);
    await transport.reopen(lease, version, "r2");
    await transport.snapshot(lease);
    await transport.reload(lease, version);
    await transport.close(lease, version);
    await transport.closeMany(lease, [version]);
    await transport.revoke("unused");

    const grant = { op: "grant", instance: "one", path: "/report.html", source: "local", requestId: "r1" };
    expect(vi.mocked(invoke).mock.calls).toEqual([
      ["viewer_local_html", { request: { op: "attach" } }],
      ["viewer_local_html", { request: grant }],
      ["viewer_local_html", { request: { ...grant, readOnlyReason: "read-only" } }],
      ["viewer_local_html", { request: { op: "open", instance: "one", grantId: "grant", requestId: "r1" } }],
      ["viewer_local_html", { request: { op: "reuse", instance: "one", grantId: "selection", requestId: "r3" } }],
      ["viewer_local_html", { request: { op: "focus", instance: "one", grantId: "grant", requestId: "r1" } }],
      ["viewer_local_html", { request: { op: "cancelFocus", instance: "one", grantId: "grant", requestId: "r1" } }],
      ["viewer_local_html", { request: { op: "acceptFocus", instance: "one", notice: "nonce" } }],
      ["viewer_local_html", { request: { op: "detach", instance: "one", activeId: "doc", documents: [{ id: "doc", generation: 8 }] } }],
      ["viewer_local_html", { request: { op: "receiveDetach", instance: "one" } }],
      ["viewer_local_html", { request: { op: "pending", instance: "one" } }],
      ["viewer_local_html", { request: { op: "reopen", instance: "one", id: "doc", generation: 8, requestId: "r2" } }],
      ["viewer_local_html", { request: { op: "snapshot", instance: "one" } }],
      ["viewer_local_html", { request: { op: "reload", instance: "one", id: "doc", generation: 8 } }],
      ["viewer_local_html", { request: { op: "close", instance: "one", id: "doc", generation: 8 } }],
      ["viewer_local_html", { request: { op: "closeMany", instance: "one", documents: [{ id: "doc", generation: 8 }] } }],
      ["viewer_local_html_cancel_grant", { grantId: "unused" }],
    ]);
  });
});
