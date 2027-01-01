import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { DatabaseRecord } from "../../../lib/orchestration/databaseSession";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { treeTarget } from "../../../stubs/commands/orchestrationDatabase";
import { mariaExample } from "../../../stubs/commands/orchestrationMaria";
import { objectPathsExample } from "../../../stubs/commands/orchestrationObjectPaths";
import { scoreFixture } from "../../../stubs/commands/orchestrationRedisScores";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const locale = getLocale();
const url = location.href;
const timeout = { timeout: 8000 };
const binding = { generation: "browser-stub-gen-1", taskId: "T-141", dispatchId: "disp-141" };
const original = "a90b3e73-76cf-48e1-89a8-45fff2f80698";
const next = "08e531c2-53ef-49d2-a628-26cf8a2e5313";
const actions = [
  { prefix: "maria", fixture: "mariadb-session", endpoint: "orchestration_database_session", count: 0,
    target: mariaExample.targetRef, reference: "mariadbTarget", consent: "acknowledgeMariadb" },
  { prefix: "redis-scores", fixture: "redis-public-scores", endpoint: "orchestration_database_session", count: 3,
    target: scoreFixture.targetRef, reference: "publicScoresTarget", consent: "acknowledgePublicScores" },
  { prefix: "object-paths", fixture: "object-paths", endpoint: "orchestration_storage_session", count: 2,
    target: objectPathsExample.targetRef, reference: "pathsTarget", consent: "acknowledgePaths" },
  { prefix: "db", fixture: "ssh-session&sshTree=subtree", endpoint: "orchestration_remote_session", count: 0,
    target: treeTarget(true).targetRef, reference: "treeTarget", consent: "acknowledgeTree" },
] as const;
type Domain = typeof actions[number];

beforeEach(async () => {
  const { webcrypto } = await vi.importActual<{ webcrypto: Crypto }>("node:crypto");
  vi.stubGlobal("crypto", webcrypto);
  setLocale("en");
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState(fleet.getInitialState(), true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  setLocale(locale);
  vault.setState(vault.getInitialState(), true);
  window.history.replaceState({}, "", url);
});

function controls(domain: Domain) {
  const key = (name: string) => "fleet-" + domain.prefix + "-" + name;
  const id = (name: string) => screen.getByTestId(key(name));
  const missing = (name: string) => screen.queryByTestId(key(name));
  const press = (name: string) => act(async () => { fireEvent.click(id(name)); });
  const calls = (kind: string) => invoke.mock.calls.filter(([name, args]) =>
    name === domain.endpoint && args.request.command.type === kind).map(([, args]) => args.request.command);
  return { id, missing, press, calls };
}

async function enter(fixture: string, second = false) {
  window.history.replaceState({}, "", "/?fleetFixture=" + fixture);
  resetOrchestrationStub();
  render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
  const task = await screen.findByTestId("fleet-task-item-" + (second ? "T-142" : "T-141"), {}, timeout);
  await act(async () => { fireEvent.click(task); });
}

async function authorize(domain: Domain) {
  const { id, press, calls } = controls(domain);
  await press("list");
  const target = await screen.findByTestId("fleet-db-target", {}, timeout);
  fireEvent.change(target, { target: { value: domain.target } });
  await press("review");
  if (domain.prefix === "db") {
    const confirm = () => act(async () => { fireEvent.click(screen.getByTestId("confirm-dialog-confirm")); });
    expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("trusted channel");
    await confirm();
    expect(screen.getByTestId("confirm-dialog-message")).toHaveTextContent("docs/guide");
    expect(calls("start")).toHaveLength(0);
    await confirm();
  } else {
    await waitFor(() => expect(id("role")).not.toBeChecked(), timeout);
    for (let i = 0; i < domain.count; ++i) {
      if (i) await press("next");
      expect(id("member")).not.toBeChecked();
      await press("member");
      expect(id("start")).toBeDisabled();
    }
    await press("role");
    expect(id("start")).toBeDisabled();
    await press(domain.prefix === "maria" ? "columns" : "projection");
    expect(id("start")).toBeEnabled();
    await press("start");
  }
  expect(calls("start")).toHaveLength(1);
  expect(calls("start")[0][domain.consent]).toMatchObject({ confirmed: true, targetRef: domain.target });
}

it.each(actions)("rejects a withdrawn result returning as ready, then allows a new $fixture approval", async (domain) => {
  const at = Date.now() - 3000;
  const ready: DatabaseRecord = { operationId: original, dispatchId: binding.dispatchId, state: "ready",
    startedAtMs: at, updatedAtMs: at + 500, expiresAtMs: at + 88000 };
  const revoked: DatabaseRecord = { ...ready, state: "revoked", updatedAtMs: at + 1000 };
  const earlier = Array.from({ length: 19 }, (_, index) => {
    const startedAtMs = at - (index + 1) * 120000;
    return { ...revoked, operationId: "f79718ff-9711-4b42-a30c-" + String(index).padStart(12, "0"),
      startedAtMs, updatedAtMs: startedAtMs + 1000, expiresAtMs: startedAtMs + 90000 };
  });
  const { id, missing, press, calls } = controls(domain);
  let rows = [ready];
  invoke.mockImplementation(async (name, args) => {
    if (name !== domain.endpoint) return invokeOrchestration(name, args);
    const command = args.request.command;
    if (command.type === "history") return { ...binding, status: "history", items: structuredClone(rows) };
    if (command.type === "cancel") {
      rows = [revoked];
      return { ...binding, status: "revoked", operationId: original };
    }
    if (command.type === "start") {
      const now = Date.now();
      const pending = { ...ready, operationId: next, startedAtMs: now, updatedAtMs: now, expiresAtMs: now + 45000 };
      rows = [pending, ...rows.slice(0, 19)];
      return { ...binding, status: "started", review: command.review, operationId: next, expiresAtMs: pending.expiresAtMs,
        [domain.reference]: domain.target };
    }
    return invokeOrchestration(name, args);
  });

  await enter(domain.fixture);
  expect(id("cancel")).toBeEnabled();
  await press("cancel");
  expect(id("history")).toHaveTextContent(original);
  expect(missing("cancel")).toBeNull();
  expect(id("list")).toBeEnabled();
  rows = [];
  await press("refresh");
  expect(id("history")).not.toHaveTextContent(original);
  expect(id("list")).toBeEnabled();
  rows = [{ ...ready, updatedAtMs: revoked.updatedAtMs }];
  await press("refresh");
  expect(missing("cancel")).toBeNull();
  expect(id("notice")).toHaveAttribute("role", "alert");
  expect(id("history")).not.toHaveTextContent(original);
  expect(id("list")).toBeDisabled();
  expect(calls("cancel")).toEqual([{ type: "cancel", operationId: original }]);
  expect(calls("start")).toHaveLength(0);
  rows = [revoked, ...earlier];
  await press("refresh");
  expect(id("history")).toHaveTextContent(original);
  expect(id("history")).toHaveTextContent(earlier[18].operationId);
  expect(id("list")).toBeEnabled();
  await authorize(domain);
  await waitFor(() => expect(id("history")).toHaveTextContent(next), timeout);
  expect(id("history")).toHaveTextContent(original);
  expect(id("history")).toHaveTextContent(earlier[17].operationId);
  expect(id("history")).not.toHaveTextContent(earlier[18].operationId);
  expect(id("history")).not.toHaveTextContent(domain.target);
  expect(id("cancel")).toBeEnabled();
  expect(calls("cancel")).toHaveLength(1);
});

it.each(actions.slice(0, 3))("recovers the original withdrawal after two inconsistent $fixture fixture reads", async (domain) => {
  const { id, missing, press, calls } = controls(domain);
  await enter(domain.fixture + "&catalogReplay=1" + (domain.prefix === "redis-scores" ? "&scoreReady=1" : ""), true);
  expect(id("cancel")).toBeEnabled();
  await press("cancel");
  expect(id("history")).toHaveTextContent("Access ended before release");
  expect(missing("cancel")).toBeNull();
  await press("refresh");
  expect(id("history")).toHaveTextContent("No recorded reads for this task.");
  await press("refresh");
  expect(id("notice")).toHaveAttribute("role", "alert");
  expect(missing("cancel")).toBeNull();
  expect(id("list")).toBeDisabled();
  expect(id("refresh")).toHaveFocus();
  await press("refresh");
  expect(id("history")).toHaveTextContent("Access ended before release");
  expect(id("list")).toBeEnabled();
  expect(missing("cancel")).toBeNull();
  expect(calls("cancel")).toHaveLength(1);
  expect(calls("start")).toHaveLength(0);
});
