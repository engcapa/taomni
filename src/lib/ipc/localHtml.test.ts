import { describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { localHtmlTransport as transport } from "./localHtml";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

describe("offline preview IPC", () => {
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
    await transport.snapshot(lease);
    await transport.reload(lease, version);
    await transport.close(lease, version);
    await transport.revoke("unused");

    const grant = { op: "grant", instance: "one", path: "/report.html", source: "local", requestId: "r1" };
    expect(vi.mocked(invoke).mock.calls).toEqual([
      ["viewer_local_html", { request: { op: "attach" } }],
      ["viewer_local_html", { request: grant }],
      ["viewer_local_html", { request: { ...grant, readOnlyReason: "read-only" } }],
      ["viewer_local_html", { request: { op: "open", instance: "one", grantId: "grant", requestId: "r1" } }],
      ["viewer_local_html", { request: { op: "snapshot", instance: "one" } }],
      ["viewer_local_html", { request: { op: "reload", instance: "one", id: "doc", generation: 8 } }],
      ["viewer_local_html", { request: { op: "close", instance: "one", id: "doc", generation: 8 } }],
      ["viewer_local_html_cancel_grant", { grantId: "unused" }],
    ]);
  });
});
