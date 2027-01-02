import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";

const original = "6".repeat(64);
const leaving = "e".repeat(16);
const returning = "7".repeat(16);

async function open(kind = "paid", amount = "3.000000001") {
  await entry("restricted&paidLimit=1&continuation=group&returnPayer=" + kind);
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-subset");
  edit("limited-amount", amount);
  edit("limited-end", deadline);
  absent("limited-replace");
  click("limited-exit-2");
  expect(el("limited-replace")).toHaveTextContent(leaving);
}

async function review(paid = true) {
  await open(paid ? "paid" : "1");
  const choice = paid ? "limited-readmit-paid" : "limited-readmit";
  expect(el(choice)).not.toBeChecked();
  click(choice);
  expect(el(paid ? "limited-readmit" : "limited-readmit-paid")).toBeDisabled();
  absent("limited-readmit-group");
  click("limited-review");
  expect(await ready("limited-reduced")).toHaveTextContent("No balance transfers");
  expect(calls()[0]).toMatchObject({
    type: "replacePayer", previousAccounts: 2, previousFunding: original,
    exitingAccounts: [leaving], readmit: paid ? "inactive" : "unused",
  });
  expect(el("limited-member-1")).toHaveFocus();
  expect(el("limited-member-2").parentElement).toHaveTextContent("The unused USD 2.000000001 stays with this account");
  expect(el("limited-member-3").parentElement).toHaveTextContent(returning);
  expect(el("limited-member-3").parentElement).toHaveTextContent(paid ? "2.500000001" : "4.000000001");
  click("limited-member-1");
  click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-3");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const value of [leaving, returning, original, "No balance transfers"]) expect(dialog).toHaveTextContent(value);
}

it.each([true, false])("accepts exactly one earlier member and one exit, paid history %s", async (paid) => {
  await review(paid);
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.restrictedFunding.accounts = 2;
    return { generation: request.generation, result: { ...result, previousFunding: original, previousAccounts: 2,
      readmittedAccount: returning, exitingAccounts: [leaving] } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("limited-active")).toHaveTextContent("2 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ readmittedAccount: returning, exitingAccounts: [leaving],
    consents: [{ type: "continue" }, { type: "leave" }, { type: paid ? "readmitInactive" : "readmit" }] });
  expect(writes()[0]).not.toHaveProperty("combinedExit");
});

it("clears the return choice if the departing payer changes", async () => {
  await open();
  click("limited-readmit-paid");
  click("limited-exit-2");
  absent("limited-replace");
  expect(el("limited-review")).toBeDisabled();
  click("limited-exit-1");
  expect(el("limited-readmit-paid")).not.toBeChecked();
  expect(el("limited-replace")).toHaveTextContent("1".repeat(16));
  click("limited-review");
  expect(calls()[0].type).toBe("recheckSubset");
  expect(calls()[0]).not.toHaveProperty("readmit");
});

it("withholds any review that would require the outgoing account's unused balance", async () => {
  await open("paid", "5.500000003");
  click("limited-readmit-paid");
  click("limited-review");
  await ready("limited-error");
  absent("limited-member-1");
  expect(writes()).toHaveLength(0);
});

it.each(["return", "exit", "paid", "kind"])("rejects a changed %s in the review", async (field) => {
  await open();
  click("limited-readmit-paid");
  invoke.mockImplementation(async (command, args) => {
    const response = await invokeOrchestration(command, args) as { result?: {
      status: string; exitingAccounts: string[];
      consents: { type: string; original: { accountAlias: string; earlier: { remainingNano: string } } }[];
    } };
    const r = response.result;
    if (r?.status === "review") {
      if (field === "exit") r.exitingAccounts = ["1".repeat(16)];
      if (field === "return") r.consents[2].original.accountAlias = leaving;
      if (field === "paid") r.consents[2].original.earlier.remainingNano = "4000000001";
      if (field === "kind") r.consents[2].type = "readmit";
    }
    return response;
  });
  click("limited-review");
  await ready("limited-error");
  absent("limited-member-1");
  expect(writes()).toHaveLength(0);
});

it("revokes the two-sided decision on Vault withdrawal before confirmation", async () => {
  await review();
  act(() => { vault.setState({ state: "locked" }); });
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  absent("limited-member-3");
  expect(writes()).toHaveLength(0);
});

it("keeps the departure and independent original limit explicit in Chinese", async () => {
  setLocale("zh-CN");
  await open();
  expect(el("limited-replace")).toHaveTextContent("不转移");
  click("limited-readmit-paid");
  click("limited-review");
  const note = await ready("limited-reduced");
  for (const label of [leaving, returning, "不转移"]) expect(note).toHaveTextContent(label);
  expect(writes()).toHaveLength(0);
});

it("still offers ordinary readmission when Core also publishes voluntary exits", async () => {
  await entry("restricted&paidLimit=1&continuation=group&returnPayer=paid&voluntaryPayers=1");
  expect(fleet.getState().capabilities).toContain("billing.restrictedVoluntaryPayers");
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-open");
  expect(el("limited-readmit-paid")).not.toBeChecked();
  expect(el("limited-readmit-group")).not.toBeChecked();
  absent("limited-replace");
});

it("discards the replacement if Core withdraws and restores it before rendering", async () => {
  await review();
  const old = confirm();
  const { capabilities } = fleet.getState();
  await act(async () => {
    fleet.setState({ capabilities: capabilities.filter((name) => name !== "billing.restrictedReplacement") });
    fleet.setState({ capabilities });
    old.click();
  });
  expect(writes()).toHaveLength(0);
  absent("limited-apply");
  absent("independent-result");
  expect(calls().at(-1)?.type).toBe("cancel");
});

it.each(["exit", "member", "size"])("refuses a changed %s after submission without repeating it", async (kind) => {
  await review();
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.restrictedFunding.accounts = kind === "size" ? 1 : 2;
    return { generation: request.generation, result: { ...result, previousFunding: original, previousAccounts: 2,
      readmittedAccount: kind === "member" ? leaving : returning, exitingAccounts: [kind === "exit" ? returning : leaving] } };
  });
  await act(async () => { fireEvent.click(confirm()); });
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it("sums only the continuing and returning balances at the nanodollar boundary", async () => {
  await open("paid&voluntaryPayers=1", "5.500000002");
  click("limited-readmit-paid");
  click("limited-review");
  expect(await ready("limited-summary")).toHaveTextContent("5.500000002");
  expect(el("limited-reduced")).toHaveTextContent("No balance transfers");
  expect(writes()).toHaveLength(0);
});

it("does not spend one nanodollar of the departing balance", async () => {
  await open("paid", "5.500000003");
  click("limited-readmit-paid");
  click("limited-review");
  await ready("limited-error");
  absent("limited-member-1");
  expect(writes()).toHaveLength(0);
});

it("does not offer replacement on the older capability set", async () => {
  await entry("restricted&paidLimit=1&continuation=group");
  act(() => { fleet.setState({ capabilities: fleet.getState().capabilities.filter((c) => c !== "billing.restrictedReplacement") }); });
  click("independent-read");
  await ready("independent-result");
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-subset");
  click("limited-exit-2");
  absent("limited-replace");
  absent("limited-readmit-paid");
  absent("return-replacement-gap");
  absent("return-replacement-remaining");
});

async function earlierDeparture(paid = true) {
  await open((paid ? "paid" : "1") + "&replacementGap=3");
  absent("return-replacement-gap");
  click(paid ? "limited-readmit-paid" : "limited-readmit");
  expect(el("return-replacement-gap")).not.toBeChecked();
  absent("return-single-gap");
  click("return-replacement-gap");
  expect(el("limited-review")).toBeDisabled();
  edit("return-depth", "3");
  expect(el("limited-review")).toBeEnabled();
}

async function approveEarlier(paid = true) {
  await earlierDeparture(paid);
  click("limited-review");
  const summary = await ready("return-series");
  const history = ["One account left 3 renewals ago", "All 2 accounts stayed", "3 accounts became 2", "2019-10-01", "2019-12-02"];
  for (const text of history) expect(summary).toHaveTextContent(text);
  expect(calls()[0]).toMatchObject({
    type: "replacePayer", previousFunding: original, previousAccounts: 2, replacementGapPeriods: 3,
    exitingAccounts: [leaving], readmit: paid ? "inactive" : "unused",
  });
  expect(calls()[0]).not.toHaveProperty("singleGapPeriods");
  absent("return-capacity");
  absent("omit-return-1");
  expect(el("limited-member-1")).toHaveFocus();
  click("limited-member-1");
  click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-3");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const text of [leaving, returning, original, "No balance transfers", ...history,
    paid ? "Only USD 2.500000001 remains" : "4.000000001"]) expect(dialog).toHaveTextContent(text);
  expect(writes()).toHaveLength(0);
}

async function answerEarlier(fault?: string) {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.restrictedFunding.accounts = 2;
    if (fault === "approval") {
      const rows = result.consents as { original: { reduction: { periods: { approvedAtMs: number }[] } } }[];
      rows[2].original.reduction.periods[1].approvedAtMs++;
    }
    return { generation: request.generation, result: {
      ...result, previousFunding: original, previousAccounts: 2, exitingAccounts: [leaving],
      ...(fault === "group" ? { readmittedAccounts: [returning] } : { readmittedAccount: returning }),
      ...(fault === "ordinary" ? {} : fault === "mode" ? { singleGapPeriods: 3 } : { replacementGapPeriods: fault === "depth" ? 2 : 3 }),
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each([true, false])("R2266 replaces one payer after a verified absence with paid history %s", async (paid) => {
  await approveEarlier(paid);
  await answerEarlier();
  expect(await ready("limited-active")).toHaveTextContent("2 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    replacementGapPeriods: 3, previousAccounts: 2, readmittedAccount: returning, exitingAccounts: [leaving],
    consents: [{ type: "continue" }, { type: "leave" }, { type: paid ? "readmitInactive" : "readmit" }],
  });
  for (const key of ["groupReview", "readmittedAccounts", "singleGapPeriods", "combinedExit"]) {
    expect(writes()[0]).not.toHaveProperty(key);
  }
});

it.each(["ordinary", "mode", "depth", "group", "approval"])("R2266 retires an inconsistent %s replacement receipt without retry", async (fault) => {
  await approveEarlier();
  await answerEarlier(fault);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  absent("return-series");
  expect(writes()).toHaveLength(1);
});

it("R2266 clears the earlier length on changing the mode or either party and blocks invalid lengths", async () => {
  await earlierDeparture();
  for (const invalid of ["", "1", "03", "３", "4 ", "13"]) {
    edit("return-depth", invalid);
    expect(el("limited-review")).toBeDisabled();
    expect(el("return-depth")).toHaveAttribute("aria-invalid", "true");
  }
  edit("return-depth", "3");
  click("return-replacement-gap");
  absent("return-depth");
  click("return-replacement-gap");
  expect(el("return-depth")).toHaveValue("");
  edit("return-depth", "3");
  click("limited-readmit-paid");
  click("limited-readmit");
  expect(el("return-replacement-gap")).not.toBeChecked();
  click("return-replacement-gap");
  edit("return-depth", "3");
  click("limited-exit-2");
  absent("return-replacement-gap");
  click("limited-exit-1");
  click("limited-readmit-paid");
  expect(el("return-replacement-gap")).not.toBeChecked();
  absent("return-depth");
  expect(calls()).toEqual([]);
});

it("R2266 rejects a changed intermediate roster before presenting a replacement", async () => {
  await earlierDeparture();
  invoke.mockImplementation(async (command, args) => {
    const response = await invokeOrchestration(command, args) as { result?: {
      status: string; consents: { original: { reduction: { periods: { before: number }[] } } }[];
    } };
    if (response.result?.status === "review") response.result.consents[2].original.reduction.periods[1].before++;
    return response;
  });
  click("limited-review");
  await ready("limited-error");
  absent("return-series");
  absent("limited-member-1");
  expect(writes()).toHaveLength(0);
});

it("R2266 shows the earlier departure in Chinese and cancels the original approval on Vault loss", async () => {
  setLocale("zh-CN");
  await earlierDeparture();
  expect(el("return-replacement-gap").parentElement).toHaveTextContent("更早");
  click("limited-review");
  expect(await ready("return-series")).toHaveTextContent("第 3 次续期时仅一户退出");
  act(() => vault.setState({ state: "locked" }));
  absent("return-series");
  absent("limited-member-1");
  expect(writes()).toHaveLength(0);
  expect(calls().at(-1)?.type).toBe("cancel");
});

async function timedReplacement(gap: boolean) {
  const first = Date.now();
  const checkedAt = first + 10_000;
  const clock = vi.spyOn(Date, "now").mockReturnValue(first);
  if (gap) await earlierDeparture();
  else {
    await open();
    click("limited-readmit-paid");
  }
  clock.mockReturnValue(checkedAt);
  click("limited-review");
  await ready("limited-reduced");
  for (const id of ["limited-member-1", "limited-member-2", "limited-member-3", "limited-agree"]) click(id);
  return { clock, checkedAt, ticket: calls().at(-1).ticket };
}

it.each([false, true])("R2389 drops an unsent review after the clock falls between the two source checks, gap %s", async (gap) => {
  const { clock, checkedAt, ticket } = await timedReplacement(gap);
  click("limited-apply");
  const old = await screen.findByTestId("confirm-dialog-confirm");
  clock.mockReturnValue(checkedAt - 1);
  await act(async () => { fireEvent.click(old); });
  expect(writes()).toHaveLength(0);
  expect(calls().filter((op) => op.type === "cancel")).toEqual([{ type: "cancel", ticket }]);
  await ready("independent-error");
  absent("limited-member-3");
  clock.mockReturnValue(checkedAt + 1);
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-subset");
  expect(el("limited-exit-2")).not.toBeChecked();
  absent("limited-replace");
  absent("limited-apply");
  fireEvent.click(old);
  expect(writes()).toHaveLength(0);
});

it("R2389 binds the review timestamp and original dispatches to the visible replacement and the confirmation", async () => {
  const { checkedAt } = await timedReplacement(false);
  const notice = el("limited-reduced");
  expect(notice).toHaveTextContent("Original dispatches checked");
  expect(notice).toHaveTextContent(new Date(checkedAt).toISOString());
  act(() => setLocale("zh-CN"));
  expect(notice).toHaveTextContent("留任、退出和回归账户的原始派发");
  click("limited-apply");
  const message = await screen.findByTestId("confirm-dialog-message");
  expect(message).toHaveTextContent("留任、退出和回归账户的原始派发");
  expect(message).toHaveTextContent(new Date(checkedAt).toISOString());
  expect(message).not.toHaveTextContent("native_session_ref");
});

it("R2389 stops before opening a confirmation for a review that is now in the future", async () => {
  const { clock, checkedAt, ticket } = await timedReplacement(false);
  clock.mockReturnValue(checkedAt - 1);
  click("limited-apply");
  expect(screen.queryByTestId("confirm-dialog-confirm")).toBeNull();
  await ready("independent-error");
  expect(calls().at(-1)).toEqual({ type: "cancel", ticket });
  expect(writes()).toHaveLength(0);
});

it("R2389 requests a fresh budget for a receipt predating the review, with no second write or cancellation", async () => {
  const { clock, checkedAt } = await timedReplacement(false);
  click("limited-apply");
  const approve = await screen.findByTestId("confirm-dialog-confirm");
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.restrictedFunding.accounts = 2;
    clock.mockReturnValue(checkedAt - 1);
    return { generation: request.generation, result: { ...result, previousFunding: original, previousAccounts: 2,
      readmittedAccount: returning, exitingAccounts: [leaving] } };
  });
  await act(async () => { fireEvent.click(approve); });
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).not.toHaveProperty("asOfMs");
  expect(calls().some((op) => op.type === "cancel")).toBe(false);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
});

async function jointExit(paid = true) {
  await open((paid ? "paid" : "1") + "&replacementRemaining=2");
  absent("return-replacement-remaining");
  click(paid ? "limited-readmit-paid" : "limited-readmit");
  expect(el("return-replacement-remaining")).not.toBeChecked();
  click("return-replacement-remaining");
  expect(el("return-replacement-gap")).toBeDisabled();
  expect(el("limited-review")).toBeDisabled();
  edit("return-depth", "2");
  expect(el("limited-review")).toBeEnabled();
}

async function approveLast(paid = true) {
  await jointExit(paid);
  click("limited-review");
  const summary = await ready("return-series");
  const history = ["Several accounts left together 2 renewals ago", "3 accounts became 1",
    "rose from 1 to 2", leaving, "2019-11-01", "2019-12-02"];
  for (const text of history) expect(summary).toHaveTextContent(text);
  expect(calls()[0]).toMatchObject({ type: "replacePayer", readmit: paid ? "inactive" : "unused",
    previousFunding: original, previousAccounts: 2, exitingAccounts: [leaving], replacementRemainingPeriods: 2 });
  expect(calls()[0]).not.toHaveProperty("replacementGapPeriods");
  expect(el("limited-member-1")).toHaveFocus();
  absent("omit-return-1");
  absent("return-capacity");
  click("limited-member-1");
  click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-3");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const text of [...history, original, returning, "No balance transfers",
    paid ? "Only USD 2.500000001 remains" : "4.000000001"]) expect(dialog).toHaveTextContent(text);
  expect(writes()).toHaveLength(0);
}

async function answerLast(fault?: string) {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.restrictedFunding.accounts = 2;
    const mode = fault === "group" ? { remainingPeriods: 2 } : fault === "single" ? { replacementGapPeriods: 2 }
      : fault === "missing" ? {} : { replacementRemainingPeriods: fault === "depth" ? 3 : 2 };
    return { generation: request.generation, result: {
      ...result, previousFunding: original, previousAccounts: 2, exitingAccounts: [leaving],
      readmittedAccount: returning, ...mode,
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each([true, false])("R2874 reviews the last account from a joint departure and replaces a payer once, paid %s", async (paid) => {
  await approveLast(paid);
  await answerLast();
  expect(await ready("limited-active")).toHaveTextContent("2 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ previousFunding: original, previousAccounts: 2, replacementRemainingPeriods: 2,
    exitingAccounts: [leaving], readmittedAccount: returning,
    consents: [{ type: "continue" }, { type: "leave" }, { type: paid ? "readmitInactive" : "readmit" }] });
  for (const key of ["replacementGapPeriods", "remainingPeriods", "groupReview", "readmittedAccounts", "combinedExit"]) {
    expect(writes()[0]).not.toHaveProperty(key);
  }
});

it.each(["group", "single", "missing", "depth"])("R2874 rejects a %s receipt for a joint replacement without resubmitting it", async (fault) => {
  await approveLast();
  await answerLast(fault);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  expect(writes()).toHaveLength(1);
});

it("R2874 forgets the depth on mode or exit changes and cancels this review on Vault lock", async () => {
  setLocale("zh-CN");
  await jointExit();
  expect(el("return-replacement-remaining").parentElement).toHaveTextContent("同批退出");
  click("return-replacement-remaining");
  absent("return-depth");
  click("return-replacement-gap");
  expect(el("return-replacement-remaining")).toBeDisabled();
  expect(el("return-depth")).toHaveValue("");
  click("return-replacement-gap");
  click("return-replacement-remaining");
  edit("return-depth", "2");
  click("limited-exit-2");
  absent("return-depth");
  click("limited-exit-2");
  click("limited-readmit-paid");
  expect(el("return-replacement-remaining")).not.toBeChecked();
  click("return-replacement-remaining");
  expect(el("return-depth")).toHaveValue("");
  edit("return-depth", "2");
  click("limited-review");
  expect(await ready("return-series")).toHaveTextContent("最后一户将替换所选付款账户");
  act(() => vault.setState({ state: "locked" }));
  absent("return-series");
  absent("limited-member-1");
  expect(writes()).toHaveLength(0);
  expect(calls().at(-1)?.type).toBe("cancel");
});

it("R2874 rejects a history where the proposed returner is already back", async () => {
  await jointExit();
  invoke.mockImplementation(async (command, args) => {
    const response = await invokeOrchestration(command, args) as { result?: {
      status: string; consents: { original: { reduction: { periods: { rejoined: { accountAlias: string }[] }[] } } }[];
    } };
    if (response.result?.status === "review") {
      response.result.consents[2].original.reduction.periods[0].rejoined[0].accountAlias = returning;
    }
    return response;
  });
  click("limited-review");
  await ready("limited-error");
  absent("limited-member-1");
  absent("return-series");
  expect(writes()).toHaveLength(0);
});

it("R2874 cannot fund even one extra nano-USD from the account leaving this time", async () => {
  await jointExit();
  edit("limited-amount", "5.500000003");
  click("limited-review");
  await ready("limited-error");
  absent("limited-member-1");
  expect(writes()).toHaveLength(0);
});
