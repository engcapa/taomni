import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { getLocale, setLocale } from "../../../lib/i18n";
import { readUndoCopies, retireCopy } from "../../../lib/orchestration/documentExpiry";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration, resetOrchestrationStub } from "../../../stubs/commands/orchestration";
import { AgentsPlatformView } from "../AgentsPlatformView";
import { archivedOwnerLosses, transientArchivedOwnerLoss } from "./archivedOwnerLoss";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
const id = (key: string) => screen.getByTestId("fleet-copy-" + key);
const choose = (index: number) => fireEvent.change(id("choice"), { target: {
  value: (id("choice") as HTMLSelectElement).options[index].value,
} });
const binding = { generation: "browser-stub-gen-1", runId: "run-billing-1" };
const url = window.location.href;
const locale = getLocale();
const endpoint = "orchestration_document_expiry";
const commands = () => invoke.mock.calls.filter(([cmd]) => cmd === endpoint).map(([, args]) => args.request.command);

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  window.history.replaceState({}, "", "/?fleetFixture=archived-run&undoCopies=1");
  setLocale("en");
  fleet.setState(fleet.getInitialState(), true);
  resetOrchestrationStub();
  invoke.mockReset().mockImplementation(invokeOrchestration);
});
afterEach(() => {
  cleanup();
  vault.setState(vault.getInitialState(), true);
  setLocale(locale);
  window.history.replaceState({}, "", url);
});

async function open() {
  render(<AgentsPlatformView />);
  fireEvent.click(await screen.findByTestId("fleet-task-item-T-143"));
  fireEvent.click(await screen.findByTestId("fleet-undo-expiry"));
  await screen.findByTestId("fleet-copy-modal");
}

it("keeps retained and uncertain files protected and separates one confirmation from every other record", async () => {
  await open();
  expect(id("cancel")).toHaveFocus();
  expect(id("entries")).toHaveTextContent("Still within the retention period");
  expect(id("entries")).toHaveTextContent("Identity or recovery state is uncertain");
  expect(id("entries")).toHaveTextContent("An earlier removal stopped after staging");
  expect((id("choice") as HTMLSelectElement).options).toHaveLength(4);
  expect(id("confirm")).toBeDisabled();
  expect(id("apply")).toBeDisabled();
  choose(1);
  fireEvent.click(id("confirm"));
  expect(id("apply")).toBeEnabled();
  choose(2);
  expect(id("apply")).toBeDisabled();
  expect(id("confirm")).not.toBeChecked();
  choose(3);
  expect(id("apply")).toHaveTextContent("Record absence");
  expect(id("modal")).toHaveTextContent("No file will be deleted");
  act(() => setLocale("zh-CN"));
  expect(id("modal")).toHaveTextContent("本次不会删除文件");
  fireEvent.click(id("confirm"));
  fireEvent.click(id("next"));
  await waitFor(() => expect(id("choice")).toBeDisabled());
  expect(id("confirm")).not.toBeChecked();
  expect(id("apply")).toBeDisabled();
  expect(id("cancel")).toHaveFocus();
  fireEvent.click(id("cancel"));
  await waitFor(() => expect(screen.queryByTestId("fleet-copy-modal")).toBeNull());
  expect(commands().map((v) => v.type)).toEqual(["preview", "next", "dismiss"]);
});

it("refuses an unverified deletion and never retries on refresh or Escape", async () => {
  await open();
  choose(1);
  fireEvent.click(id("confirm"));
  fireEvent.click(id("apply"));
  expect(await screen.findByTestId("fleet-copy-notice")).toHaveTextContent("could not be verified");
  expect(commands()[1]).toEqual({ type: "apply", previewId: expect.any(String), id: expect.any(String), confirmed: true });
  fireEvent.click(screen.getByTestId("fleet-undo-expiry"));
  expect(await screen.findByTestId("fleet-copy-confirm")).toBeDisabled();
  fireEvent.keyDown(id("cancel"), { key: "Escape" });
  await waitFor(() => expect(screen.queryByTestId("fleet-copy-modal")).toBeNull());
  expect(commands().map((v) => v.type)).toEqual(["preview", "apply", "preview", "dismiss"]);
});

it.each(["epoch", "generation", "capability", "ownership", "frozen", "task"])("drops the selection on %s change", async (which) => {
  await open();
  choose(1);
  fireEvent.click(id("confirm"));
  act(() => {
    if (which === "epoch") vault.setState({ securityEpoch: vault.getState().securityEpoch + 1 });
    if (which === "generation") fleet.setState({ generation: "other" });
    if (which === "capability") fleet.setState({ capabilities: [] });
    if (which === "ownership") fleet.setState({ windowLabel: "viewer" });
    if (which === "frozen") fleet.setState({ runs: fleet.getState().runs.map((run) => ({ ...run, state: "frozen" })) });
    if (which === "task") fireEvent.click(screen.getByTestId("fleet-task-item-T-142"));
  });
  await waitFor(() => expect(screen.queryByTestId("fleet-copy-modal")).toBeNull());
  expect(commands().map((v) => v.type)).toEqual(["preview"]);
});

it("closes both archive workflows on Vault lock", async () => {
  await open();
  fireEvent.click(id("cancel"));
  await waitFor(() => expect(screen.queryByTestId("fleet-copy-modal")).toBeNull());
  fireEvent.click(screen.getByTestId("fleet-retention-preview"));
  await screen.findByTestId("fleet-retention-modal");
  act(() => vault.setState({ state: "locked", securityEpoch: 11 }));
  expect(screen.queryByTestId("fleet-retention-modal")).toBeNull();
  expect(screen.queryByTestId("fleet-undo-expiry")).toBeNull();
});

it("checks the original Run, snapshot, copy identity and exact result including absence after a lost receipt", async () => {
  const page = await readUndoCopies(binding);
  for (const patch of [{ runId: "other" }, { generation: "old" }, { expiresAtMs: Date.now() - 1 },
    { items: [page.items[1], page.items[1]], more: false }, { items: [], more: true }, { path: "unsafe" },
    { items: [{ ...page.items[0], bytes: null }], more: false }, { items: [{ ...page.items[0], copy: "x" }], more: false }]) {
    invoke.mockResolvedValueOnce({ ...page, ...patch });
    await expect(readUndoCopies(binding)).rejects.toThrow();
  }
  const count = commands().length;
  for (const change of [{ runId: "other" }, { generation: "old" }, { path: "private" },
    { items: [page.items[0], ...page.items] }, { expiresAtMs: Number.NaN }, { expiresAtMs: Date.now() + 100000 }]) {
    await expect(readUndoCopies(binding, { ...page, ...change })).rejects.toThrow();
    await expect(retireCopy(binding, { ...page, ...change }, page.items[0].id)).rejects.toThrow();
  }
  expect(commands()).toHaveLength(count);
  const receipt = { ...binding, previewId: page.previewId, operationId: "875ea09e-0f5f-420a-988b-e6d92649d248" };
  for (const row of page.items.slice(3)) {
    await expect(retireCopy(binding, page, row.id)).rejects.toThrow();
  }
  expect(commands().filter((c) => c.type === "apply")).toHaveLength(0);
  for (const row of page.items.slice(0, 3)) {
    const status = row.state === "missing" ? "absenceRecorded" : "removed";
    const result = { ...receipt, id: row.id, status };
    for (const patch of [{ status: row.state === "missing" ? "removed" : "absenceRecorded" },
      { previewId: "other" }, { operationId: "" }, { id: "wrong" }, { contents: "raw" }]) {
      invoke.mockResolvedValueOnce({ ...result, ...patch });
      await expect(retireCopy(binding, page, row.id)).rejects.toThrow();
    }
    invoke.mockResolvedValueOnce(result);
    await expect(retireCopy(binding, page, row.id)).resolves.toEqual(status);
  }
});

it.each(archivedOwnerLosses)("undo copy review retires consent after transient archived owner loss: %s", async (reason) => {
  await open();
  choose(1);
  fireEvent.click(id("confirm"));
  const apply = id("apply");
  await act(async () => { transientArchivedOwnerLoss(reason); apply.click(); });
  expect(screen.queryByTestId("fleet-copy-modal")).toBeNull();
  expect(screen.queryByTestId("fleet-copy-notice")).toBeNull();
  expect(commands().map(({ type }) => type)).toEqual(["preview"]);
  fireEvent.click(screen.getByTestId("fleet-undo-expiry"));
  expect(await screen.findByTestId("fleet-copy-confirm")).toBeDisabled();
  expect(id("choice")).toHaveValue("");
});
