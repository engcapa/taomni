import moduleManifest from "../../../../src-tauri/plugins/mfa/module.json";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import { sshRevisionAction, sftpVerifyAction, type DatabaseRecord } from "../../../lib/orchestration/databaseSession";
import { readRemoteCatalog, readRemoteHistory, readRevisionHistory } from "../../../lib/orchestration/remoteSession";
import { authorizeAuthentication, reviewAuthentication, type AuthenticationReview } from "../../../lib/orchestration/sshAuthentication";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { authenticationTarget, remoteTarget } from "../../../stubs/commands/orchestrationDatabase";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const url = location.href;
const locale = getLocale();
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const target = authenticationTarget();
const agent = "Claude Code";
const owner = "subscription-1";
const op = "75297fda-5fdc-4f39-9cd9-03e839d3d028";
const round = "ac101fea-569e-4724-9c9b-0183a2ae4c62";
const ticket = "30d4aacc-3bee-4e01-b6fb-1ea6c9bfa454";
const calls = (type: string) => invoke.mock.calls.filter(([cmd, args]) =>
  cmd === "orchestration_remote_session" && args.request.command.type === type).map(([, args]) => args.request);
const id = (name: string) => screen.getByTestId("fleet-" + name);
const ready = (name: string) => screen.findByTestId("fleet-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-" + name);
const click = (name: string) => fireEvent.click(id(name));
const confirm = () => fireEvent.click(screen.getByTestId("confirm-dialog-confirm"));

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open(mode = "challenge") {
  window.history.replaceState({}, "", "/?fleetFixture=ssh-session&sshAuth=" + mode);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  fireEvent.click(await ready("task-item-T-141"));
  await ready("db-session");
  if (mode === "catalog") await waitFor(() => expect(id("db-list")).toBeEnabled());
  else if (mode !== "submitted") await ready("ssh-auth-review");
}

async function inspect() {
  await open();
  click("ssh-auth-review");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const expected of ["release_reader@release.invalid:22", target.ssh.hostKeySha256,
    "/srv/taomni/example", "a".repeat(40), moduleManifest.version, agent, binding.taskId, binding.dispatchId, op, round]) {
    expect(message).toHaveTextContent(expected);
  }
  expect(screen.getByTestId("confirm-dialog-cancel")).toHaveFocus();
  expect(id("ssh-auth-review")).toBeDisabled();
  expect(message).not.toHaveTextContent("\\n");
  expect(message.querySelector("input")).toBeNull();
}

it("shows independent authentication before the initial password decision and never starts on dismissal", async () => {
  await open("catalog");
  click("db-list");
  fireEvent.change(await ready("db-target"), { target: { value: target.targetRef } });
  expect(id("ssh-auth-required")).toHaveTextContent("separate request");
  click("db-review");
  await screen.findByTestId("confirm-dialog-confirm");
  await act(async () => { confirm(); });
  expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("After the saved password");
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await ready("db-notice");
  expect(calls("start")).toHaveLength(0);
  expect(calls("authorizeAuthentication")).toHaveLength(0);
});

it("displays one verified challenge and withdraws only the original connection on cancellation", async () => {
  await inspect();
  fireEvent.click(screen.getByTestId("confirm-dialog-cancel"));
  await waitFor(() => expect(calls("cancel")).toHaveLength(1));
  expect(calls("cancel")[0]).toEqual({ ...binding, command: { type: "cancel", operationId: op } });
  expect(calls("authorizeAuthentication")).toHaveLength(0);
});

it("sends only opaque consent and treats an uncertain receipt as a reason to refresh, never retry", async () => {
  await inspect();
  await act(async () => { confirm(); });
  expect((await ready("db-notice"))).toHaveTextContent("No matching receipt");
  const [review] = calls("reviewAuthentication");
  const [submit] = calls("authorizeAuthentication");
  expect(review.subscriptionId).toBeTruthy();
  expect(submit).toEqual({ ...binding, subscriptionId: review.subscriptionId, command: {
    type: "authorizeAuthentication", operationId: op, consent: {
      roundId: round, targetRef: target.targetRef, confirmed: true, expiresAtMs: expect.any(Number), view: expect.any(String),
    },
  } });
  expect(calls("authorizeAuthentication")).toHaveLength(1);
  expect(absent("ssh-auth-review")).toBeNull();
  expect(id("db-refresh")).toHaveFocus();
});

it("blocks a changed principal even with an otherwise plausible target reference", async () => {
  await open("changed");
  click("ssh-auth-review");
  expect(await ready("ssh-auth-error")).toHaveTextContent("Could not verify");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(id("ssh-auth-review")).toBeDisabled();
  expect(id("db-cancel")).toBeEnabled();
  expect(calls("authorizeAuthentication")).toHaveLength(0);
});

it("keeps approval distinct from an accepted factor and never offers a second submission", async () => {
  await open("submitted");
  await waitFor(() => expect(id("db-history")).toHaveTextContent("Waiting for SSH"));
  expect(absent("ssh-auth-review")).toBeNull();
  expect(id("db-history")).not.toHaveTextContent("ready for");
  expect(id("db-cancel")).toBeEnabled();
});

it.each(["vault", "owner", "hidden"])("dismisses a pending dialog on %s loss without a decision", async (loss) => {
  await inspect();
  act(() => {
    if (loss === "vault") vault.setState({ transitionPending: true });
    else if (loss === "owner") fleet.setState({ subscriptionId: "another" });
    else {
      vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
      document.dispatchEvent(new Event("visibilitychange"));
    }
  });
  await waitFor(() => expect(screen.queryByTestId("confirm-dialog-message")).toBeNull());
  expect(calls("authorizeAuthentication")).toHaveLength(0);
  expect(calls("cancel")).toHaveLength(0);
});

function session(): { record: DatabaseRecord; preview: AuthenticationReview } {
  const now = Date.now();
  return {
    record: { operationId: op, dispatchId: binding.dispatchId, state: "reading", authentication: "awaitingAuthentication",
      startedAtMs: now - 1000, updatedAtMs: now - 900, expiresAtMs: now + 85000 },
    preview: { ...binding, subscriptionId: owner, status: "authenticationReview", operationId: op, agentId: agent,
      roundId: round, view: ticket, expiresAtMs: now + 20000, method: "keyboard-interactive",
      moduleVersion: "0.1.6", target: { ...target, ssh: { root: "/srv/taomni/example",
        expectedRevision: "a".repeat(40), hostKeySha256: target.ssh.hostKeySha256, authenticator: "totp-v1" },
        environment: "test" }, route: { mode: "direct" } },
  };
}

it("admits the two transient states only on SSH and keeps database and SFTP histories closed", async () => {
  const { record: { authentication, ...record } } = session();
  const wire = { ...binding, status: "history", items: [{ ...record, state: authentication }] };
  invoke.mockResolvedValue(wire);
  expect((await readRevisionHistory(binding))[0].authentication).toBe("awaitingAuthentication");
  await expect(readRemoteHistory(binding)).rejects.toThrow();
  invoke.mockResolvedValue({ ...wire, items: [{ ...wire.items[0], view: ticket }] });
  await expect(readRevisionHistory(binding)).rejects.toThrow();
});

it("rejects mixed authentication catalogs, unknown methods and extra credential fields", async () => {
  const catalog = (targets: unknown[]) => ({ ...binding, status: "catalog", targets, route: { mode: "direct" } });
  for (const targets of [
    [{ ...target, ssh: { ...target.ssh, authenticator: "hotp" } }],
    [{ ...target, ssh: { ...target.ssh, accountId: "private" } }],
    [target, { ...remoteTarget(false), id: "fallback", targetRef: "c".repeat(64) }],
  ]) {
    invoke.mockResolvedValueOnce(catalog(targets));
    await expect(readRemoteCatalog(binding, sshRevisionAction)).rejects.toThrow();
  }
  const sftp = remoteTarget(true);
  invoke.mockResolvedValueOnce(catalog([{ ...sftp, ssh: { ...sftp.ssh, authenticator: "totp-v1" } }]));
  await expect(readRemoteCatalog(binding, sftpVerifyAction)).rejects.toThrow();
});

it("accepts a bound challenge from the reviewed module manifest", async () => {
  const { preview, record } = session();
  invoke.mockResolvedValueOnce({ ...preview, moduleVersion: moduleManifest.version })
    .mockResolvedValueOnce({ ...binding, status: "catalog", targets: [target], route: preview.route });
  await expect(reviewAuthentication(binding, owner, record, agent)).resolves.toEqual(preview);
});

it("rejects substituted SSH details even when the catalog reference is unchanged", async () => {
  for (const patch of [
    { root: "/srv/taomni/another" }, { expectedRevision: "b".repeat(40) },
    { hostKeySha256: "SHA256:" + "B".repeat(42) + "E" },
  ]) {
    const { preview, record } = session();
    const other = { ...preview.target, ssh: { ...preview.target.ssh, ...patch } };
    invoke.mockResolvedValueOnce(preview)
      .mockResolvedValueOnce({ ...binding, status: "catalog", targets: [other], route: preview.route });
    await expect(reviewAuthentication(binding, owner, record, agent)).rejects.toThrow();
  }
  expect(calls("list")).toHaveLength(3);
  expect(calls("authorizeAuthentication")).toHaveLength(0);
});

it("rejects an unbound, expired, enlarged or credential-bearing challenge before showing it", async () => {
  const { preview, record } = session();
  for (const patch of [
    { generation: "other" }, { dispatchId: "elsewhere" }, { subscriptionId: "wrong" }, { agentId: "different" },
    { roundId: ticket }, { roundId: "invalid" }, { method: "password" }, { moduleVersion: "0.1.3" },
    { moduleVersion: "0.1.4" }, { moduleVersion: "0.1.5" }, { moduleVersion: "0.1.7" },
    { moduleVersion: "0.1.6+unreviewed" },
    { expiresAtMs: Date.now() - 1 }, { expiresAtMs: Date.now() + 32000 }, { challengeText: "unexpected" },
    { target: { ...target, ssh: { ...target.ssh, accountId: "unknown" } } },
  ]) {
    invoke.mockResolvedValueOnce({ ...preview, ...patch });
    await expect(reviewAuthentication(binding, owner, record, agent)).rejects.toThrow();
  }
  expect(calls("list")).toHaveLength(0);
});

it("checks every returned identifier and never treats a login result as the submission receipt", async () => {
  const { preview } = session();
  const receipt = {
    ...binding, subscriptionId: owner, status: "authenticating", operationId: op,
    roundId: round, view: ticket, expiresAtMs: preview.expiresAtMs, targetRef: preview.target.targetRef,
  };
  for (const patch of [{ subscriptionId: "wrong" }, { status: "authenticated" }, { view: round },
    { operationId: ticket }, { roundId: op }, { targetRef: "b".repeat(64) }, { code: "unexpected" },
    { expiresAtMs: preview.expiresAtMs - 1 }]) {
    invoke.mockResolvedValueOnce({ ...receipt, ...patch });
    await expect(authorizeAuthentication(binding, owner, preview)).rejects.toThrow();
  }
  invoke.mockResolvedValueOnce(receipt);
  await expect(authorizeAuthentication(binding, owner, preview)).resolves.toBeUndefined();
  invoke.mockClear();
  await expect(authorizeAuthentication(binding, owner, { ...preview, expiresAtMs: Date.now() - 1 })).rejects.toThrow();
  expect(calls("authorizeAuthentication")).toHaveLength(0);
});

it("discards prior consent when the original subscription is restored within one render", async () => {
  await inspect();
  const stale = screen.getByTestId("confirm-dialog-confirm");
  const subscriptionId = fleet.getState().subscriptionId;
  act(() => {
    fleet.setState({ subscriptionId: "other" });
    fleet.setState({ subscriptionId });
  });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  fireEvent.click(stale);
  expect(calls("authorizeAuthentication")).toHaveLength(0);
});
