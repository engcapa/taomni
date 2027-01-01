import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
// Register the fixture's IPC mocks before the fleet store loads its client.
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";

const returning = "7".repeat(16);
const current = "e".repeat(16);
const source = "6".repeat(64);

async function prepare(kind: "paid" | "unused" = "paid", depth = 2) {
  await entry("restricted&paidLimit=1&continuation=group&returnPayer=all&remainingReturn=" + kind
    + (depth === 2 ? "" : "&reviewDuration=" + depth));
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-open");
  edit("limited-amount", "5.000000002");
  edit("limited-end", deadline);
  expect(el("return-remaining")).not.toBeChecked();
  click("return-remaining");
  expect(el("limited-review")).toBeDisabled();
  edit("return-depth", String(depth));
}

async function decide(kind: "paid" | "unused" = "paid") {
  await prepare(kind);
  click("limited-review");
  const summary = await ready("return-series");
  const evidence = ["Several accounts left together 2 renewals ago", current + " (left 2 renewals back)",
    "3 accounts became 1", "rose from 1 to 2", "2019-11-02", "2019-12-01"];
  for (const fact of evidence) expect(summary).toHaveTextContent(fact);
  expect(calls()[0]).toMatchObject({
    type: "readmitGroup", previousAccounts: 2, previousFunding: source, remainingPeriods: 2,
  });
  absent("omit-return-1");
  absent("return-capacity");
  absent("limited-member-4");
  click("limited-member-1");
  click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  expect(el("limited-apply")).toBeDisabled();
  click("limited-member-3");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const fact of [...evidence, returning, kind === "paid" ? "Only USD 2.500000001 remains" : "4.000000001"]) {
    expect(message).toHaveTextContent(fact);
  }
  expect(writes()).toHaveLength(0);
}

async function acknowledge(fault = "") {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const receipt = acknowledgement(request.action.operation);
    receipt.budget.limitNano = "5000000002";
    receipt.budget.restrictedFunding.accounts = 3;
    if (fault === "history") {
      const rows = receipt.consents as { original: { reduction: { periods: { rejoined: { accountAlias: string }[] }[] } } }[];
      rows[2].original.reduction.periods[0].rejoined[0].accountAlias = "1".repeat(16);
    }
    return { generation: request.generation, result: {
      ...receipt, previousFunding: fault === "funding" ? "1".repeat(64) : source, previousAccounts: 2,
      ...(fault === "mode" ? { rejoinedPeriods: 2 } : { remainingPeriods: fault === "depth" ? 3 : 2 }),
      readmittedAccounts: [fault === "identity" ? current : returning],
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each(["paid", "unused"] as const)("R2440 carries a %s final account through separate confirmation", async (kind) => {
  await decide(kind);
  await acknowledge();
  expect(await ready("limited-active")).toHaveTextContent("3 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    remainingPeriods: 2, previousAccounts: 2, previousFunding: source, readmittedAccounts: [returning],
    confirmed: true, restrictDispatch: true,
  });
  for (const key of ["readmittedAccount", "singleGapPeriods", "absentPeriods", "rejoinedPeriods", "groupReview"]) {
    expect(writes()[0]).not.toHaveProperty(key);
    expect(calls()[0]).not.toHaveProperty(key);
  }
});

it.each(["mode", "depth", "identity", "history", "funding"])("R2440 rejects stale %s without retry", async (fault) => {
  await decide();
  await acknowledge(fault);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  absent("return-series");
  expect(writes()).toHaveLength(1);
});

it("R2440 discards an earlier mode's count and keeps an eight-approval history in Chinese", async () => {
  await prepare("paid", 8);
  for (const id of ["limited-readmit", "limited-readmit-paid", "limited-readmit-group", "return-absent", "return-single-gap"]) {
    expect(el(id)).toBeDisabled();
    expect(el(id)).not.toBeChecked();
  }
  for (const id of ["return-retained", "return-rejoined", "return-repeated"]) absent(id);
  click("return-remaining");
  absent("return-depth");
  click("return-single-gap");
  edit("return-depth", "2");
  expect(el("return-remaining")).toBeDisabled();
  click("return-single-gap");
  click("return-remaining");
  expect(el("return-depth")).toHaveValue("");
  expect(el("limited-review")).toBeDisabled();
  edit("return-depth", "8");
  act(() => setLocale("zh-CN"));
  click("limited-review");
  const summary = await ready("return-series");
  for (const text of ["第 8 次续期时，多户共同退出", "只可恢复最后一户的剩余额度",
    current + "（从最近往前第 8 次续期时退出）", "2019-05-01", "2019-12-02"]) {
    expect(summary).toHaveTextContent(text);
  }
  expect(writes()).toHaveLength(0);
});

it.each(["Vault", "group"])("R2440 drops all three approvals after losing %s access", async (lost) => {
  await decide();
  const old = confirm();
  await act(async () => {
    if (lost === "Vault") vault.setState({ state: "locked", requiresUnlock: true });
    else fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "billing.restrictedGroup") });
  });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  absent("return-series");
  fireEvent.click(old);
  expect(writes()).toHaveLength(0);
});

it("R2440 cancels the last-return ticket if time goes back before the second check", async () => {
  const first = Date.now();
  const clock = vi.spyOn(Date, "now").mockReturnValue(first);
  await prepare();
  clock.mockReturnValue(first + 10_000);
  click("limited-review");
  await ready("return-series");
  const ticket = calls().at(-1).ticket;
  for (const id of ["limited-member-1", "limited-member-2", "limited-member-3", "limited-agree", "limited-apply"]) click(id);
  const old = await screen.findByTestId("confirm-dialog-confirm");
  clock.mockReturnValue(first + 9_999);
  await act(async () => { fireEvent.click(old); });
  await ready("independent-error");
  expect(calls().filter((op) => op.type === "cancel")).toEqual([{ type: "cancel", ticket }]);
  absent("limited-member-3");
  clock.mockReturnValue(first + 10_001);
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-open");
  expect(el("return-remaining")).not.toBeChecked();
  absent("return-depth");
  fireEvent.click(old);
  expect(writes()).toHaveLength(0);
});
