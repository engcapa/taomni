import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { checkedCells, type Cell } from "./localWorkbook";
import {
  publicArea, publicCheck, publicPreview, publicStart, type Audience, type Chosen, type Proposal,
} from "./publicWorkbook";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const base = { generation: "g", taskId: "task", dispatchId: "dispatch" };
const owner: Audience = {
  ...base, subscriptionId: "sub", runId: "run", agentId: "Codex", context: "78252607-3a4b-4474-877e-6263095a8175",
};
const now = 1800000000000;
const sheet = { index: 1, name: "Report" };
const choice: Chosen = {
  review: "ce94355d-3490-4b5a-8742-ea9d9bf4a8b5", context: owner.context, expiresAtMs: now + 120000,
  file: { name: "public.xlsx", digest: "f".repeat(64), bytes: 7115, sheets: [sheet] },
};

function offer(range: string, values: (string | number | boolean)[]): Proposal {
  const addresses = publicArea(range)!.addresses;
  const cells = values.map((value, i): Cell => ({
    address: addresses[i], value: String(value),
    kind: typeof value === "number" ? "number" : typeof value === "boolean" ? "boolean" : value ? "text" : "blank",
  }));
  return {
    ...choice, proposal: "f972c501-a388-4af8-b1e9-05b34563fb44", expiresAtMs: now + 60000,
    runId: owner.runId, agentId: owner.agentId, sheet, range, cells,
  };
}

function preview(item: Proposal) {
  invoke.mockResolvedValueOnce({ ...base, ...item, status: "review" });
  return publicPreview(owner, choice, 1, item.range);
}

beforeEach(() => {
  vi.spyOn(Date, "now").mockReturnValue(now);
  invoke.mockReset();
});
afterEach(() => { vi.restoreAllMocks(); });

const cases: [string, (string | number | boolean)[]][] = [
  ["B3:D3", ["P a", "s.s", "Wo_rd"]],
  ["Z2:AA3", ["验", "", "证", "码"]],
  ["A1:B3", ["ac", "West", "cess", "North", "key", "East"]],
  ["Z3:AA6", ["Auth", "A", "", "B", "ori", "C", "zation", "D"]],
  ["D2:G2", ["1 2", "34", "56", "78"]],
  ["A1:D1", ["a pi", false, 42, "k e y"]],
];

it.each(cases)("rejects split public text in %s without altering the private cell contract", async (range, values) => {
  const item = offer(range, values);
  expect(checkedCells(item.cells, publicArea(range)!.addresses)).toEqual(item.cells);
  await expect(preview(item)).rejects.toThrow();
});

it("rechecks a changed review before any check or approval is sent", async () => {
  const item = offer("A1:C1", ["Plan", "row", "ready"]);
  await expect(preview(item)).resolves.toMatchObject(item);
  item.cells.forEach((cell, i) => { cell.value = ["to", "k", "en"][i]; });
  await expect(publicCheck(owner, choice, item)).rejects.toThrow();
  await expect(publicStart(owner, choice, item, true, () => true)).rejects.toThrow();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it("keeps typed numbers, booleans, blank positions and mixed ranges intact", async () => {
  for (const values of [[123, 456, 789, 123], [true, false, true, false], ["Sales", -12.5, "", true]]) {
    const item = offer("Z1:AA2", values);
    await expect(preview(item)).resolves.toMatchObject(item);
  }
});
