import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { FleetArtifactRetirement } from "../FleetArtifactRetirement";
import { FleetUndoExpiry } from "../FleetUndoExpiry";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const url = window.location.href;
const target = { runId: "run-billing-1", generation: "browser-stub-gen-1", epoch: 0 };
const commands = () => invoke.mock.calls.map(([, args]) => args?.request?.command).filter(Boolean);
let hidden = false;

beforeEach(() => {
  hidden = false;
  vi.spyOn(document, "hidden", "get").mockImplementation(() => hidden);
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vault.setState(vault.getInitialState(), true);
  fleet.setState(fleet.getInitialState(), true);
  window.history.replaceState({}, "", url);
});

function revoke(reason: string) {
  const { runs, tasks, capabilities, subscriptionId } = fleet.getState();
  if (reason === "empty") { vault.setState({ state: "empty" }); vault.setState({ state: "unlocked" }); }
  if (reason === "capability") fleet.setState({ capabilities: [] });
  if (reason === "window") fleet.setState({ windowLabel: "other" });
  if (reason === "subscription") fleet.setState({ subscriptionId: null });
  if (reason === "archive") fleet.setState({ runs: runs.map((r) => ({ ...r, state: "settled" })) });
  if (reason === "replacement") fleet.setState({ runs: runs.map((r) => ({ ...r, createdAtMs: r.createdAtMs + 1 })) });
  if (reason === "ambiguous") fleet.setState({ tasks: [...tasks, tasks.find((row) => row.id === "T-143")!] });
  if (reason === "hidden") {
    hidden = true;
    document.dispatchEvent(new Event("visibilitychange"));
    hidden = false;
    document.dispatchEvent(new Event("visibilitychange"));
  }
  fleet.setState({ runs, tasks, capabilities, subscriptionId, windowLabel: "main" });
}

for (const artifact of [true, false]) {
  const name = artifact ? "artifact" : "copy";
  const selector = (field: string) => "fleet-" + name + "-" + field;
  const id = (field: string) => screen.getByTestId(selector(field));
  const open = () => screen.getByTestId(artifact ? "fleet-artifact-open" : "fleet-undo-expiry");
  async function mount() {
    const path = artifact ? "artifacts=1" : "undoCopies=1";
    window.history.replaceState({}, "", "/?fleetFixture=archived-run&" + path);
    await fleet.getState().refresh();
    fleet.setState({ selectedTaskId: "T-143" });
    render(artifact ? <FleetArtifactRetirement {...target} /> : <FleetUndoExpiry {...target} />);
  }
  async function checked() {
    await mount();
    await act(async () => { open().click(); });
    const input = id("choice") as HTMLSelectElement;
    fireEvent.change(input, { target: { value: input.options[1].value } });
    if (artifact) await act(async () => { id("check").click(); });
    fireEvent.click(id("confirm"));
    expect(id("apply")).toBeEnabled();
  }

  it.each(["empty", "capability", "window", "subscription", "archive", "replacement", "ambiguous", "hidden"])(
    "discards the " + name + " review across same-turn %s loss", async (reason) => {
      await checked();
      const apply = id("apply");
      await act(async () => { revoke(reason); apply.click(); });
      expect(commands().some((cmd) => cmd.type === "apply")).toBe(false);
      expect(screen.queryByTestId(selector("notice"))).toBeNull();
      expect(screen.queryByTestId(selector("modal"))).toBeNull();
      expect(open()).toBeEnabled();
    },
  );

  it("does not let an earlier " + name + " page reopen after permission returns", async () => {
    await mount();
    let finish!: () => void;
    invoke.mockImplementationOnce((cmd, args) => new Promise((resolve) => {
      finish = () => resolve(invokeOrchestration(cmd, args));
    }));
    fireEvent.click(open());
    await act(async () => { revoke("capability"); finish(); });
    expect(screen.queryByTestId(selector("modal"))).toBeNull();
    expect(open()).toBeEnabled();
    expect(commands().some((cmd) => cmd.type === "apply")).toBe(false);
  });

  it("keeps an unrelated refresh separate from a " + name + " grant change", async () => {
    await checked();
    const { capabilities } = fleet.getState();
    act(() => fleet.setState({ subscriptionId: "replacement", capabilities: [...capabilities, "unrelated"] }));
    expect(id("apply")).toBeEnabled();
    act(() => vault.setState({ state: "empty" }));
    expect(screen.queryByTestId(selector("modal"))).toBeNull();
  });
}
