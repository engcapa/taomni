import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const originalUrl = window.location.href;
const originalLocale = getLocale();
const item = (name: string) => screen.getByTestId("fleet-handoff-" + name);
const absent = (name: string) => screen.queryByTestId("fleet-handoff-" + name);
const press = (name: string) => fireEvent.click(item(name));
const pick = (name: string, value: string) => fireEvent.change(item(name), { target: { value } });

function calls(kind: string) {
  return invoke.mock.calls.flatMap(([cmd, args]) => cmd === "orchestration_request" &&
    args.request.command === "handoff." + kind ? [args.request.params] : []);
}

beforeEach(() => {
  setLocale("en");
  resetOrchestrationStub();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  window.history.replaceState({}, "", originalUrl);
  setLocale(originalLocale);
  vi.restoreAllMocks();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-145"));
  await screen.findByTestId("fleet-handoff-card");
}


async function selectMySql() {
  window.history.replaceState({}, "", "/?fleetFixture=mysql-read-handoff");
  await open();
  pick("target", "T-147");
  pick("purpose", "review");
  expect(absent("field-mysqlReadIssue")).toBeNull();
  pick("purpose", "diagnose");
  expect(absent("field-readIssue")).toBeNull();
  expect(item("field-mysqlReadIssue")).not.toBeChecked();
  press("field-mysqlReadIssue");
  press("review");
  return screen.findByTestId("fleet-handoff-preview");
}

it.each(["en", "zh-CN"] as const)("shares only a MySQL category and keeps the read reference private in %s", async (locale) => {
  setLocale(locale);
  const preview = await selectMySql();
  expect(preview).toHaveTextContent("mysqlPermissions");
  expect(preview).toHaveTextContent(locale === "en" ? "MySQL access or identity check failed" : "MySQL 访问权限或身份核对未通过");
  expect(item("read-origin")).toHaveTextContent("disp-145");
  expect(preview).not.toHaveTextContent("PostgreSQL");
  expect(calls("prepare")).toEqual([expect.objectContaining({ fields: ["mysqlReadIssue"], purpose: "diagnose" })]);
  await act(async () => { await fleet.getState().refresh(); });
  expect(item("approve")).toBeEnabled();
  press("approve");
  await screen.findByTestId("fleet-handoff-confirmed");
  expect(calls("confirm")).toHaveLength(1);
  expect(JSON.stringify(calls("confirm"))).not.toMatch(/sourceRead|mysqlPermissions|ba7e8d7a|dispatchId/);
  expect(absent("read-origin")).toBeNull();
  expect(absent("injected")).toBeNull();
  expect(calls("ack")).toEqual([]);
});

it("replaces a MySQL source with PostgreSQL without carrying over a field, consent or receipt", async () => {
  await selectMySql();
  const replace = (t: OrchestrationTask) => t.id === "T-145"
    ? { ...t, requestedScope: ["worktree:read", "db.postgres.describe"] } : t;
  act(() => fleet.setState((s) => ({ tasks: s.tasks.map(replace) })));
  expect(absent("preview")).toBeNull();
  expect(absent("read-origin")).toBeNull();
  expect(absent("approve")).toBeNull();
  pick("target", "T-147");
  pick("purpose", "diagnose");
  expect(absent("field-mysqlReadIssue")).toBeNull();
  expect(item("field-readIssue")).not.toBeChecked();
  expect(item("review")).toBeDisabled();
  expect(calls("confirm")).toEqual([]);
});
