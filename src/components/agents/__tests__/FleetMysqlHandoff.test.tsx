import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import type { OrchestrationTask } from "../../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { fieldMask } from "../handoffOwner";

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

async function selectMaria(variant = "") {
  window.history.replaceState({}, "", "/?fleetFixture=mariadb-read-handoff" + variant);
  await open();
  pick("target", "T-147");
  pick("purpose", "review");
  expect(absent("field-mariadbReadIssue")).toBeNull();
  pick("purpose", "diagnose");
  expect(absent("field-readIssue")).toBeNull();
  expect(absent("field-mysqlReadIssue")).toBeNull();
  expect(item("field-mariadbReadIssue")).not.toBeChecked();
  press("field-mariadbReadIssue");
  await act(async () => { press("review"); });
}

it.each(["en", "zh-CN"] as const)("keeps MariaDB diagnosis and subscription private in %s", async (locale) => {
  setLocale(locale);
  await selectMaria();
  const owner = fleet.getState().subscriptionId!;
  expect(owner).toBeTruthy();
  const preview = item("preview");
  expect(preview).toHaveTextContent("mariadbRoute");
  expect(preview).toHaveTextContent(locale === "en" ? "MariaDB connection route failed" : "MariaDB 连接路径不可用");
  expect(item("read-origin")).toHaveTextContent("disp-145");
  expect(preview).not.toHaveTextContent(/MySQL|PostgreSQL/);
  expect(preview).not.toHaveTextContent(owner);
  const binding = { sourceSubscriptionId: owner };
  expect(calls("prepare")).toEqual([expect.objectContaining({
    ...binding, fields: ["mariadbReadIssue"], purpose: "diagnose",
  })]);
  expect(item("approve")).toBeEnabled();
  await act(async () => { press("approve"); });
  expect(item("confirmed")).toBeVisible();
  expect(calls("confirm")).toEqual([expect.objectContaining({ ...binding, deliveryMode: "native" })]);
  expect(JSON.stringify(calls("confirm"))).not.toMatch(/sourceRead|mariadbRoute|ba7e8d7a|dispatchId/);
  expect(absent("read-origin")).toBeNull();
  expect(absent("injected")).toBeNull();
  expect(calls("ack")).toEqual([]);
});

it.each(["subscriber", "lock"])("forgets a MariaDB read across a transient %s change", async (change) => {
  await selectMaria();
  const owner = fleet.getState().subscriptionId;
  const approve = item("approve");
  act(() => {
    if (change === "subscriber") {
      fleet.setState({ subscriptionId: "other-main" });
      fleet.setState({ subscriptionId: owner });
    } else {
      vault.setState({ state: "locked" });
      vault.setState({ state: "unlocked" });
    }
    fireEvent.click(approve);
  });
  expect(absent("preview")).toBeNull();
  expect(absent("read-origin")).toBeNull();
  expect(absent("approve")).toBeNull();
  expect(calls("confirm")).toEqual([]);
});

it.each(["category", "newer"])("blocks a MariaDB %s mismatch before sending", async (mismatch) => {
  await selectMaria("&handoffRead=" + mismatch);
  if (mismatch === "newer") await act(async () => { press("approve"); });
  expect(item("notice")).toHaveTextContent("Could not verify the original read");
  expect(absent("preview")).toBeNull();
  expect(absent("read-origin")).toBeNull();
  expect(absent("approve")).toBeNull();
  expect(calls("confirm")).toEqual([]);
  expect(calls("ack")).toEqual([]);
});

it("assigns one exclusive receipt slot for each database engine", () => {
  const fields = ["readIssue", "mysqlReadIssue", "mariadbReadIssue"];
  const masks = fields.map((name) => fieldMask(["taskState", name]));
  expect(masks).not.toContain(0);
  expect(new Set(masks).size).toBe(3);
  for (const first of fields) {
    expect(fieldMask([first, "taskState"])).toBe(0);
    for (const second of fields) expect(fieldMask([first, second])).toBe(0);
  }
});
