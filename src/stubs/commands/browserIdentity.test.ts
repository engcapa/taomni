import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { invokeBrowser, resetBrowserStubTimersForTests } from "./browser";
import {
  resetBrowserStubForTests,
  loadState,
  saveState,
  STUB_STATE_KEY,
} from "./browserStubState";
import { listen } from "../tauri-event";
import { BROWSER_IDENTITY_CHANGE_EVENT, type BrowserBinding } from "../../lib/ipc/browserIdentity";
import type { BrowserSnapshot } from "../../lib/ipc/browser";

interface MountResult {
  leaseId: string;
  epoch: number;
  groupId: string;
  snapshot: BrowserSnapshot;
  binding: BrowserBinding;
}

async function openMain(mountId = "mount-1"): Promise<MountResult> {
  return invokeBrowser<MountResult>("browser_open", { mountId, protocol: 1 });
}

async function list() {
  return invokeBrowser<{
    identities: { id: string; name: string; state: string; isDefault: boolean; revision: number }[];
    defaultId: string;
    revision: number;
  }>("browser_identity_list");
}

describe("browser identity preview IPC stub", () => {
  beforeEach(() => {
    resetBrowserStubForTests();
    resetBrowserStubTimersForTests();
  });

  afterEach(() => {
    resetBrowserStubTimersForTests();
    resetBrowserStubForTests();
  });

  it("creates a blank default identity without touching legacy stub state", async () => {
    const legacy = {
      revision: 7,
      epochCounter: 1,
      navSeq: 0,
      idSeq: 3,
      groups: {
        main: {
          id: "group-main",
          windowLabel: "main",
          activeTabId: "tab-legacy",
          tabs: [{
            id: "tab-legacy",
            kind: "web",
            order: 0,
            pinned: false,
            title: "Legacy Page",
            committedUrl: "https://legacy.example/",
            pendingUrl: null,
            navId: 1,
            phase: "ready",
            canGoBack: false,
            canGoForward: false,
            zoom: 1,
          }],
        },
      },
      activeWindow: "main",
      leases: {},
      tabHistory: {},
      closedStack: [],
      pendingRestore: null,
      downloads: [],
      offers: [],
      decisions: [],
      offerMeta: {},
      bookmarks: [],
      history: [],
      preferences: {
        schemaVersion: 1,
        revision: 0,
        linkTarget: "internal",
        searchTemplate: "https://www.bing.com/search?q={query}",
        network: {
          mode: "none",
          custom: { enabled: true, mode: "manual", session_id: "", kind: "http", host: "", port: 3128, username: "", password_ref: "" },
        },
        localHtml: {
          scripts: true,
          networkPolicy: "block",
          network: {
            mode: "app",
            custom: { enabled: true, mode: "manual", session_id: "", kind: "http", host: "", port: 3128, username: "", password_ref: "" },
          },
        },
      },
      grants: {},
      pendingOpenRequests: {},
    };
    localStorage.setItem(STUB_STATE_KEY, JSON.stringify(legacy));
    const mount = await openMain();
    const directory = await list();
    expect(directory.identities).toHaveLength(1);
    expect(directory.identities[0].isDefault).toBe(true);
    expect(directory.defaultId).toBe(directory.identities[0].id);
    expect(mount.binding.context.identityId).toBe(directory.defaultId);
    expect(mount.snapshot.group.tabs[0].title).toBe("Legacy Page");
    expect(loadState().revision).toBe(7);
  });

  it("applies directory actions with revision conflicts and idempotent request ids", async () => {
    const initial = await list();
    expect(initial.revision).toBe(1);
    const created = await invokeBrowser<{
      accepted: boolean;
      conflict: boolean;
      directory: typeof initial;
      requestId: string;
    }>("browser_identity_apply", {
      requestId: "req-create",
      expectedRevision: 1,
      action: { type: "create", name: " Work ", color: "#225588" },
    });
    expect(created.accepted).toBe(true);
    expect(created.directory.revision).toBe(2);
    const work = created.directory.identities.find((item) => item.name === "Work")!;
    expect(work).toBeTruthy();
    const replay = await invokeBrowser<typeof created>("browser_identity_apply", {
      requestId: "req-create",
      expectedRevision: 1,
      action: { type: "create", name: "Other" },
    });
    expect(replay).toEqual(created);
    const conflict = await invokeBrowser<typeof created>("browser_identity_apply", {
      requestId: "req-conflict",
      expectedRevision: 1,
      action: { type: "create", name: "Stale" },
    });
    expect(conflict.accepted).toBe(false);
    expect(conflict.conflict).toBe(true);
    expect(conflict.directory.revision).toBe(2);
    await expect(
      invokeBrowser("browser_identity_apply", {
        requestId: "req-bad",
        expectedRevision: 2,
        action: { type: "create", name: "   " },
      }),
    ).rejects.toMatchObject({ code: "POLICY_DENIED", detailId: "identity-name", requestId: "req-bad" });
    await expect(invokeBrowser("browser_identity_apply",{requestId:"no-ticket",expectedRevision:2,action:{type:"disable",identityId:work.id}})).rejects.toMatchObject({detailId:"identity-confirmation-required"});
    const ticket=await invokeBrowser<{token:string}>("browser_identity_impact",{identityId:work.id,operation:"disable"});
    const grant = (identity: string) => ({ grant: { key: { identity } }, scope: "persistent" });
    const keep = grant(initial.defaultId);
    const grants = [keep, grant(work.id)];
    localStorage.setItem("taomni.browser.preview.module-grants.v1", JSON.stringify(grants));
    const disabled = await invokeBrowser<typeof created>("browser_identity_apply", {
      requestId: "req-disable", impactToken:ticket.token,
      expectedRevision: 2,
      action: { type: "disable", identityId: work.id },
    });
    expect(disabled.directory.identities.find((item) => item.id === work.id)?.state).toBe("disabled");
    expect(await invokeBrowser("browser_module_grants", {})).toEqual(grants);
    const enabled = await invokeBrowser<typeof created>("browser_identity_apply", {
      requestId: "req-enable",
      expectedRevision: 3,
      action: { type: "enable", identityId: work.id },
    });
    expect(enabled.directory.identities.find((item) => item.id === work.id)?.state).toBe("active");
    await expect(
      invokeBrowser("browser_identity_apply", {
        requestId: "req-delete-default", impactToken:(await invokeBrowser<{token:string}>("browser_identity_impact",{identityId:initial.defaultId,operation:"delete"})).token,
        expectedRevision: 4,
        action: { type: "delete", identityId: initial.defaultId },
      }),
    ).rejects.toMatchObject({ detailId: "identity-switch-or-default-first" });
    const deletion = await invokeBrowser<{token: string}>("browser_identity_impact", {identityId: work.id, operation: "delete"});
    await invokeBrowser("browser_identity_apply", {
      requestId: "req-delete", impactToken: deletion.token, expectedRevision: 4,
      action: { type: "delete", identityId: work.id },
    });
    expect(await invokeBrowser("browser_module_grants", {})).toEqual([keep]);
  });

  it("activates after target validation, rotates the lease and replays idempotently", async () => {
    const mount = await openMain();
    const directory = await list();
    const created = await invokeBrowser<{ directory: typeof directory }>("browser_identity_apply", {
      requestId: "req-create",
      expectedRevision: 1,
      action: { type: "create", name: "Work" },
    });
    const work = created.directory.identities.find((item) => item.name === "Work")!;
    await expect(
      invokeBrowser("browser_identity_activate", {
        requestId: "req-bad-target",
        identityId: "idn-missing",
        mountId: mount.binding.mountId,
      }),
    ).rejects.toMatchObject({ code: "NOT_FOUND", requestId: "req-bad-target" });
    expect(loadState().leases.main.leaseId).toBe(mount.leaseId);
    const activated = await invokeBrowser<{
      requestId: string;
      binding: MountResult["binding"];
      snapshot: BrowserSnapshot;
    }>("browser_identity_activate", {
      requestId: "req-activate",
      identityId: work.id,
      mountId: mount.binding.mountId,
    });
    expect(activated.binding.context.identityId).toBe(work.id);
    expect(activated.binding.leaseId).not.toBe(mount.leaseId);
    // P0 only rotated a lease around the same group. P3 must bind a different physical group.
    expect(activated.snapshot.group.id).not.toBe(mount.snapshot.group.id);
    expect(activated.snapshot.group.tabs.map(t=>t.id)).not.toEqual(mount.snapshot.group.tabs.map(t=>t.id));
    await expect(
      invokeBrowser("browser_snapshot", { leaseId: mount.leaseId, epoch: mount.epoch }),
    ).rejects.toMatchObject({ code: "STALE_OWNER" });
    const replay = await invokeBrowser<typeof activated>("browser_identity_activate", {
      requestId: "req-activate",
      identityId: work.id,
      mountId: mount.binding.mountId,
    });
    expect(replay).toEqual(activated);
    // Failed activation keeps the current binding and lease.
    await expect(
      invokeBrowser("browser_identity_activate", {
        requestId: "req-activate-disabled",
        identityId: "idn-missing",
        mountId: mount.binding.mountId,
      }),
    ).rejects.toMatchObject({ code: "NOT_FOUND" });
    expect(loadState().leases.main.leaseId).toBe(activated.binding.leaseId);
    const back = await invokeBrowser<typeof activated>("browser_identity_activate", {
      requestId: "req-back", identityId: directory.defaultId, mountId: mount.binding.mountId,
    });
    expect(back.snapshot.group).toEqual(mount.snapshot.group);
    expect(back.binding.leaseId).not.toBe(mount.leaseId);
    expect(back.binding.leaseId).not.toBe(activated.binding.leaseId);
  });

  it("delivers identity-change revision only to bound windows", async () => {
    const events: { revision: number }[] = [];
    const unlisten = await listen<{ revision: number }>(BROWSER_IDENTITY_CHANGE_EVENT, (event) => {
      events.push(event.payload);
    });
    await openMain();
    const created = await invokeBrowser<{ directory: { revision: number } }>("browser_identity_apply", {
      requestId: "req-create",
      expectedRevision: 1,
      action: { type: "create", name: "Work" },
    });
    expect(events).toEqual([{ revision: created.directory.revision }]);
    await invokeBrowser("browser_release", { leaseId: loadState().leases.main.leaseId, epoch: loadState().leases.main.epoch });
    events.length = 0;
    await invokeBrowser("browser_identity_apply", {
      requestId: "req-create-2",
      expectedRevision: created.directory.revision,
      action: { type: "create", name: "Second" },
    });
    expect(events).toEqual([]);
    unlisten();
  });

  it("discards a permission prompt after the original window remounts the same identity", async () => {
    const first = await openMain("mount-A");
    const state = loadState();
    state.pendingDecisions = [{
      binding: first.binding, requestId: "remount", window: "main",
      subject: { kind: "site", id: "https://example.test" }, capability: "clipboard",
      identityIds: [first.binding.context.identityId!], expiresAt: Date.now() + 60_000,
    }];
    saveState(state);
    await invokeBrowser("browser_release", { leaseId: first.leaseId, epoch: first.epoch });
    const second = await openMain("mount-B");
    expect(second.binding.context).toEqual(first.binding.context);
    expect(second.leaseId).not.toBe(first.leaseId);
    const result = await invokeBrowser("browser_decision_resolve", { requestId: "remount", choice: "allow" });
    expect(result).toMatchObject({ status: "discarded", reason: "decision-binding-changed", retryEntry: "new-request" });
    expect(loadState().resolvedDecisions?.remount).toBeUndefined();
  });

  it("resolves only Core pending decisions and discards duplicates and expiry", async () => {
    const mount = await openMain();
    const directory = await list();
    const identityId = mount.binding.context.identityId!;
    const state = loadState();
    state.pendingDecisions = [
      {
        binding: mount.binding,
        requestId: "dec-1",
        window: "main",
        subject: { kind: "site", id: "https://example.test" },
        capability: "clipboard",
        identityIds: [identityId],
        expiresAt: Date.now() + 60_000,
      },
      {
        binding: mount.binding,
        requestId: "dec-expired",
        window: "main",
        subject: { kind: "site", id: "https://example.test" },
        capability: "clipboard",
        identityIds: [identityId],
        expiresAt: Date.now() - 1,
      },
    ];
    saveState(state);
    const resolved = await invokeBrowser<{
      requestId: string;
      status: string;
      decision?: { requestId: string; subject: { kind: string; id: string }; decision: string; expiresAt?: number };
    }>("browser_decision_resolve", {
      requestId: "dec-1",
      choice: "allow",
      scope: "session",
    });
    expect(resolved.status).toBe("resolved");
    expect(resolved.decision?.requestId).toBe("dec-1");
    expect(resolved.decision?.subject).toEqual({ kind: "site", id: "https://example.test" });
    expect(resolved.decision?.decision).toBe("allow");
    expect(resolved.decision?.expiresAt).toBeGreaterThan(Date.now());
    const duplicate = await invokeBrowser<{ status: string; reason?: string; retryEntry?: string }>(
      "browser_decision_resolve",
      { requestId: "dec-1", choice: "deny" },
    );
    expect(duplicate).toMatchObject({ status: "discarded", reason: "decision-already-resolved", retryEntry: "new-request" });
    const expired = await invokeBrowser<{ status: string; reason?: string }>(
      "browser_decision_resolve",
      { requestId: "dec-expired", choice: "allow" },
    );
    expect(expired).toMatchObject({ status: "discarded", reason: "decision-expired" });
    await expect(
      invokeBrowser("browser_decision_resolve", { requestId: "dec-missing", choice: "allow" }),
    ).rejects.toMatchObject({ code: "NOT_FOUND", requestId: "dec-missing" });
    expect(directory.identities).toHaveLength(1);
  });
});
