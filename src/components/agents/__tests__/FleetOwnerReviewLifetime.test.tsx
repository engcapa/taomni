import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { AppDialogProvider } from "../../../lib/appDialogs";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const original = window.location.href;
const requests = () => invoke.mock.calls.filter(([cmd]) => cmd === "orchestration_local_workbook").map(([, args]) => args.request);
const calls = () => requests().map((v) => v.command.type);

beforeEach(() => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  window.history.replaceState({}, "", original);
  vault.setState(vault.getInitialState(), true);
});

function hide() {
  const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
  document.dispatchEvent(new Event("visibilitychange"));
  hidden.mockRestore();
  document.dispatchEvent(new Event("visibilitychange"));
}

describe.each([
  ["csv", "csv", "", "", "B2:D3", "cells"],
  ["workbook", "workbook", "sheet", "2", "A1:B2", "cells"],
  ["word-table", "word", "table", "1", "A2:B2", "cells"],
  ["file-pair", "file-pair", "", "", "", "result"],
])("private %s review", (fixture, panel, field, choice, range, result) => {
  const id = (part: string) => "fleet-" + panel + "-" + part;
  const click = (part: string) => fireEvent.click(screen.getByTestId(id(part)));
  const set = (part: string, value: string) => fireEvent.change(screen.getByTestId(id(part)), { target: { value } });

  async function open(extra = "") {
    window.history.replaceState({}, "", "/?fleetFixture=owner-" + fixture + extra);
    render(<AppDialogProvider><AgentsPlatformView /></AppDialogProvider>);
    await screen.findByTestId("fleet-task-item-T-141");
    fireEvent.click(screen.getByTestId("fleet-settings-btn"));
    await screen.findByTestId(id("choose"));
  }

  async function prepare() {
    click("choose");
    await screen.findByTestId(id("source"));
    if (field) set(field, choice);
    if (range) set("range", range);
    click("review");
    return screen.findByTestId("confirm-dialog-confirm");
  }

  function cleared() {
    expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
    expect(screen.queryByTestId(id("source"))).toBeNull();
    expect(screen.queryByTestId(id(result))).toBeNull();
    expect(screen.getByTestId(id("choose"))).toBeEnabled();
    expect(calls().at(-1)).toBe("clear");
    expect(requests().at(-1)?.context).toBe(requests()[0].context);
  }

  it("retires the original file and pending decision on a transient permission loss", async () => {
    await open();
    const button = await prepare();
    const { capabilities } = fleet.getState();
    act(() => {
      fleet.setState({ capabilities: [] });
      fleet.setState({ capabilities });
    });
    cleared();
    await act(async () => { fireEvent.click(button); });
    expect(calls()).not.toContain("read");
    expect(calls().filter((key) => key === "clear")).toHaveLength(1);
    await prepare();
    expect(requests().at(-1)?.context).not.toBe(requests()[0].context);
  });

  it("does not carry private values across hiding the main document", async () => {
    await open();
    fireEvent.click(await prepare());
    await screen.findByTestId(id(result));
    act(hide);
    cleared();
  });

  it("discards selected file names across a Vault transition before the next render", async () => {
    await open();
    click("choose");
    await screen.findByTestId(id("source"));
    act(() => {
      vault.setState({ transitionPending: true });
      vault.setState({ transitionPending: false });
    });
    cleared();
    expect(calls()).not.toContain("read");
  });

  it("discards a preview before a page can be restored from history", async () => {
    await open();
    click("choose");
    await screen.findByTestId(id("source"));
    act(() => { window.dispatchEvent(new Event("pagehide")); });
    cleared();
  });

  it("requires a live owner at the moment of a picker click", async () => {
    await open();
    const button = screen.getByTestId(id("choose"));
    const { subscriptionId } = fleet.getState();
    await act(async () => {
      fleet.setState({ subscriptionId: null });
      button.click();
      fleet.setState({ subscriptionId });
    });
    expect(calls()).toEqual([]);
  });

  if (fixture === "csv") it("clears a pending read before its late response can request reveal", async () => {
    await open("&holdCsv=1");
    fireEvent.click(await prepare());
    await waitFor(() => expect(calls().at(-1)).toBe("read"));
    await act(async () => { hide(); });
    cleared();
    expect(calls()).not.toContain("reveal");
  });
});
