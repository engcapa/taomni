import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import * as files from "../../../lib/ipc/files";
import { dispatchNativeFileDrop } from "../../../lib/osFileDrop";
import { catalogPins } from "../../../lib/orchestration/agentCatalog";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { FleetNewRunModal } from "../FleetNewRunModal";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const original = getLocale();
const agent = "Taomni Built-in";
const capabilities = ["run.plan", "local.inspect"];
const draft = { leadAgent: agent, objective: "Review the checkout", projectId: "/repo/项目 🦋", baseRef: "HEAD" };
const get = (field: string) => screen.getByTestId("fleet-new-run-" + field);
const change = (field: string, value: string) => fireEvent.change(get(field), { target: { value } });
const key = (key: string) => fireEvent.keyDown(get("agent"), { key });

beforeEach(() => {
  setLocale("en");
  fleet.setState({ ...fleet.getInitialState(), generation: "gen-1", windowLabel: "main",
    subscriptionId: "subscription", connected: true, capabilities }, true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  invoke.mockReset().mockResolvedValue({ ok: false });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
  setLocale(original);
});

function enter(restoredObjective?: string) {
  const submit = vi.fn(async (_input: unknown) => true);
  render(<FleetNewRunModal restoredObjective={restoredObjective} onClose={vi.fn()} onSubmit={submit} />);
  if (restoredObjective === undefined) change("objective", draft.objective);
  change("project", draft.projectId);
  change("base", draft.baseRef);
  return submit;
}

it("does not present inspection when the main window cannot pin the repository", () => {
  fleet.setState({ capabilities: ["local.inspect"] });
  enter();
  expect(get("agent")).not.toHaveTextContent(agent);
  expect(get("agent")).toHaveValue("Claude Code");
  expect(get("submit")).toBeEnabled();
  act(() => fleet.setState({ capabilities, windowLabel: "other" }));
  expect(get("agent")).not.toHaveTextContent(agent);
  act(() => fleet.setState({ windowLabel: "main" }));
  expect(get("agent")).toHaveTextContent(agent);
  act(() => vault.setState({ state: "locked" }));
  expect(get("agent")).not.toHaveTextContent(agent);
  expect(invoke).not.toHaveBeenCalled();
});

it("keeps the revoked selection visible, never falls back to Claude, and permits a direct re-selection", async () => {
  const submit = enter();
  change("agent", agent);
  expect(get("submit")).toBeEnabled();
  get("agent").focus();
  act(() => fleet.setState({ capabilities: ["run.plan"] }));
  expect(get("agent")).toHaveDisplayValue(/Taomni Built-in/);
  expect(get("agent")).toHaveFocus();
  expect(screen.getByRole("alert")).toHaveTextContent("Local inspection is unavailable");
  expect(get("submit")).toBeDisabled();
  act(() => fleet.setState({ capabilities }));
  expect(get("agent")).toHaveDisplayValue(/Taomni Built-in/);
  expect(screen.getByRole("alert")).toHaveTextContent("Select Taomni Built-in again");
  expect(get("submit")).toBeDisabled();
  fireEvent.click(get("submit"));
  expect(submit).not.toHaveBeenCalled();
  change("agent", agent);
  expect(get("agent")).toHaveValue(agent);
  expect(get("project")).toHaveValue(draft.projectId);
  expect(get("submit")).toBeEnabled();
  await act(async () => { fireEvent.click(get("submit")); });
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit).toHaveBeenCalledWith(expect.objectContaining({ ...draft, allowWrite: false }));
  expect(invoke).not.toHaveBeenCalled();
});

it("holds a restored plan after a batched revocation until the user chooses again", async () => {
  const submit = enter("Restored objective");
  change("agent", agent);
  act(() => fleet.setState({ capabilities: [...capabilities].reverse(), syncedAt: Date.now() }));
  expect(get("submit")).toBeEnabled();
  for (const revoke of [
    () => { fleet.setState({ capabilities: ["local.inspect"] }); fleet.setState({ capabilities }); },
    () => { fleet.setState({ windowLabel: "other" }); fleet.setState({ windowLabel: "main" }); },
    () => { fleet.setState({ connected: false }); fleet.setState({ connected: true }); },
    () => { vault.setState({ transitionPending: true }); vault.setState({ transitionPending: false }); },
    () => vault.setState({ securityEpoch: 5 }),
    () => { fleet.setState({ subscriptionId: null }); fleet.setState({ subscriptionId: "replacement" }); },
    () => fleet.setState({ generation: "new" }),
  ]) {
    act(revoke);
    expect(get("submit")).toBeDisabled();
    change("agent", agent);
    expect(get("submit")).toBeEnabled();
  }
  expect(submit).not.toHaveBeenCalled();
  await act(async () => { fireEvent.click(get("submit")); });
  expect(submit).toHaveBeenCalledWith(expect.objectContaining({ ...draft, objective: "Restored objective" }));
});

it("links each invalid field to its explanation and accepts a corrected Unicode checkout", () => {
  enter();
  change("agent", agent);
  change("project", "/repo:copy");
  change("base", " -option ");
  expect(get("project")).toHaveAttribute("aria-invalid", "true");
  expect(get("project")).toHaveAccessibleDescription(/colon/);
  expect(get("base")).toHaveAttribute("aria-invalid", "true");
  expect(get("base")).toHaveAccessibleDescription(/1024/);
  expect(get("submit")).toBeDisabled();
  act(() => setLocale("zh-CN"));
  expect(get("project")).toHaveAccessibleDescription(/冒号/);
  expect(get("base")).toHaveAccessibleDescription(/基准/);
  change("project", "/a" + "文".repeat(1365));
  expect(get("project")).toHaveAccessibleDescription(/4096/);
  change("project", draft.projectId);
  expect(get("project")).not.toHaveAttribute("aria-invalid");
  expect(get("submit")).toBeDisabled();
  change("base", "review/branch_1.0");
  expect(get("base")).not.toHaveAttribute("aria-invalid");
  expect(get("submit")).toBeEnabled();
  expect(invoke).not.toHaveBeenCalled();
});

it("never carries an old write selection through a read-only inspection", async () => {
  const submit = enter();
  change("scope", "edit");
  change("agent", agent);
  expect(screen.queryByTestId("fleet-new-run-scope")).toBeNull();
  expect(screen.getByTestId("fleet-plan-scope")).toHaveTextContent("Read-only checkout");
  change("agent", "Codex");
  expect(get("scope")).toHaveValue("read");
  change("project", "example");
  change("base", "主线");
  expect(get("submit")).toBeEnabled();
  await act(async () => { fireEvent.click(get("submit")); });
  expect(submit).toHaveBeenCalledWith(expect.objectContaining({ leadAgent: "Codex", allowWrite: false }));
});

it("also allows keyboard re-selection with all 37 separately configured PTY programs", () => {
  const ptyPresets = [...catalogPins].filter(([, [, transport]]) => transport === "pty")
    .map(([id, [name]], index) => ({ id, name, version: "2.0", peerRef: (index + 1).toString(16).padStart(64, "0") }));
  fleet.setState({ ptyPresets });
  const submit = enter();
  get("agent").focus();
  key("Enter");
  key("t");
  key("Enter");
  expect(get("agent")).toHaveAttribute("data-value", agent);
  act(() => fleet.setState({ capabilities: ["run.plan"] }));
  expect(get("agent")).toHaveTextContent(agent);
  expect(get("submit")).toBeDisabled();
  act(() => fleet.setState({ capabilities }));
  expect(get("submit")).toBeDisabled();
  key("Enter");
  key("t");
  key("Enter");
  expect(get("agent")).toHaveAttribute("data-value", agent);
  expect(get("agent")).toHaveFocus();
  expect(get("submit")).toBeEnabled();
  expect(submit).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
});

it("stops local requests at the store boundary before a legacy run.create or an invalid run.plan", async () => {
  const create = fleet.getState().createRunWithTasks;
  fleet.setState({ capabilities: ["local.inspect"] });
  expect(await create(draft)).toBe(false);
  fleet.setState({ capabilities, windowLabel: "other" });
  expect(await create(draft)).toBe(false);
  fleet.setState({ windowLabel: "main" });
  expect(await create({ ...draft, projectId: "/project:copy" })).toBe(false);
  expect(await create({ ...draft, allowWrite: true })).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
  await create(draft);
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(invoke).toHaveBeenCalledWith("orchestration_request", {
    request: expect.objectContaining({ command: "run.plan", params: { ...draft, requestedScope: ["worktree:read"] } }),
  });
});

const browse = () => screen.getByTestId("fleet-local-repo-browse");

it("opens one directory picker only on request, keeps the original after cancel, and does not inspect on selection", async () => {
  const submit = enter();
  expect(screen.queryByTestId("fleet-local-repo-browse")).toBeNull();
  change("agent", agent);
  const choose = vi.spyOn(files, "selectOnePath").mockResolvedValueOnce(null).mockResolvedValueOnce("/work/团队 📁");
  expect(browse()).toHaveAccessibleName("Browse…");
  const user = userEvent.setup();
  browse().focus();
  await user.keyboard("{Enter}");
  expect(browse()).toHaveFocus();
  expect(get("project")).toHaveValue(draft.projectId);
  expect(get("submit")).toBeEnabled();
  await user.keyboard(" ");
  expect(choose).toHaveBeenCalledTimes(2);
  expect(choose).toHaveBeenCalledWith({ title: "Choose a local Git repository", directory: true });
  expect(get("project")).toHaveValue("/work/团队 📁");
  expect(submit).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
});

it("keeps input on a picker failure and refuses an unrepresentable choice without showing native diagnostics", async () => {
  enter();
  change("agent", agent);
  const choose = vi.spyOn(files, "selectOnePath").mockRejectedValueOnce(new Error("/private/error"));
  await act(async () => { fireEvent.click(browse()); });
  expect(screen.getByRole("alert")).toHaveTextContent("project field is unchanged");
  expect(screen.queryByText(/private\/error/)).toBeNull();
  for (const path of ["/trailing-space ", "/with\nnewline", "/not:allowed", "relative"]) {
    choose.mockResolvedValueOnce(path);
    await act(async () => { fireEvent.click(browse()); });
    expect(get("project")).toHaveValue(draft.projectId);
  }
  change("project", "/other");
  expect(screen.queryByRole("alert")).toBeNull();
});

it("drops a late picker after editing, agent replacement, or same-turn loss and return of ownership", async () => {
  const submit = enter();
  change("agent", agent);
  let resolve!: (value: string) => void;
  vi.spyOn(files, "selectOnePath").mockImplementation(() => new Promise((done) => { resolve = done; }));
  const open = () => {
    fireEvent.click(browse());
    expect(browse()).toBeDisabled();
    expect(get("submit")).toBeDisabled();
  };
  open();
  change("project", "/edited");
  get("base").focus();
  await act(async () => resolve("/late"));
  expect(get("project")).toHaveValue("/edited");
  expect(get("base")).toHaveFocus();
  open();
  change("agent", "Codex");
  change("agent", agent);
  await act(async () => resolve("/late"));
  expect(get("project")).toHaveValue("/edited");
  open();
  await act(async () => {
    vault.setState({ requiresUnlock: true });
    vault.setState({ requiresUnlock: false });
    resolve("/late");
  });
  expect(get("project")).toHaveValue("/edited");
  expect(get("submit")).toBeDisabled();
  expect(screen.queryByTestId("fleet-local-repo-browse")).toBeNull();
  change("agent", agent);
  expect(browse()).toBeEnabled();
  expect(submit).not.toHaveBeenCalled();
});

it("accepts a single path dropped over the project field and ignores stale or unrelated native drops", () => {
  const submit = enter();
  change("agent", agent);
  const drop = (data: string) => fireEvent.drop(get("project"), {
    dataTransfer: { types: ["text/uri-list"], getData: () => data },
  });
  for (const uri of ["file:///tmp/one\nfile:///tmp/two", "file://other-host/project", "file:///tmp/path?query", "https://example.invalid"]) {
    drop(uri);
    expect(get("project")).toHaveValue(draft.projectId);
  }
  drop("file:///work/one%20two");
  expect(get("project")).toHaveValue("/work/one two");
  const native = (path: string) => act(() => dispatchNativeFileDrop({ clientX: 2, clientY: 3, paths: [path] }));
  const previous = Object.getOwnPropertyDescriptor(document, "elementFromPoint");
  const hit = vi.fn(() => get("base"));
  Object.defineProperty(document, "elementFromPoint", { configurable: true, value: hit });
  try {
    native("/wrong");
    expect(get("project")).toHaveValue("/work/one two");
    hit.mockImplementation(() => get("project"));
    native("/work/仓库");
    expect(get("project")).toHaveValue("/work/仓库");
    act(() => fleet.setState({ windowLabel: "other" }));
    native("/wrong");
    drop("file:///wrong");
    expect(get("project")).toHaveValue("/work/仓库");
  } finally {
    if (previous) Object.defineProperty(document, "elementFromPoint", previous);
    else Reflect.deleteProperty(document, "elementFromPoint");
  }
  expect(submit).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
});

it("restores keyboard focus after a system dialog and ignores a completion after the modal unmounts", async () => {
  const submit = enter();
  change("agent", agent);
  let resolve!: (value: string | null) => void;
  vi.spyOn(files, "selectOnePath").mockImplementation(() => new Promise((done) => { resolve = done; }));
  browse().focus();
  fireEvent.click(browse());
  browse().blur();
  await act(async () => resolve(null));
  expect(browse()).toHaveFocus();
  fireEvent.click(browse());
  cleanup();
  await act(async () => resolve("/discarded"));
  expect(submit).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
});

it("keeps an open picker through a continuous same-owner renewal and rejects a real subscription gap", async () => {
  const submit = enter();
  change("agent", agent);
  let resolve!: (value: string) => void;
  vi.spyOn(files, "selectOnePath").mockImplementation(() => new Promise((done) => { resolve = done; }));
  fireEvent.click(browse());
  await act(async () => {
    fleet.setState({ loading: true });
    fleet.setState({ loading: false, subscriptionId: "renewed", capabilities: [...capabilities].reverse() });
    resolve("/work/renewed");
  });
  expect(get("agent")).toHaveValue(agent);
  expect(get("project")).toHaveValue("/work/renewed");
  expect(get("submit")).toBeEnabled();
  fireEvent.click(browse());
  await act(async () => {
    fleet.setState({ subscriptionId: null });
    fleet.setState({ subscriptionId: "replacement" });
    resolve("/ignored");
  });
  expect(get("project")).toHaveValue("/work/renewed");
  expect(get("submit")).toBeDisabled();
  expect(screen.queryByTestId("fleet-local-repo-browse")).toBeNull();
  expect(submit).not.toHaveBeenCalled();
});
