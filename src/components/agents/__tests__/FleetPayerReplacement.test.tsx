import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it } from "vitest";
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
});
