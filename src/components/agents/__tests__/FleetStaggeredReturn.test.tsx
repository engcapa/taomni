import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";
import { setLocale } from "../../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../../stores/vaultStore";

const restored = "e".repeat(16);
const candidate = "7".repeat(16);
const previousFunding = "6".repeat(64);

async function prepare(kind: "paid" | "unused", depth = 3) {
  await entry("restricted&paidLimit=1&continuation=group&returnPayer=all&staggeredReturn=" + kind
    + (depth === 3 ? "" : "&reviewDuration=" + depth));
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-open");
  edit("limited-amount", "5.000000002");
  edit("limited-end", deadline);
  expect(el("return-staggered")).not.toBeChecked();
  click("return-staggered");
  expect(el("limited-review")).toBeDisabled();
  edit("return-depth", String(depth));
}

async function decide(kind: "paid" | "unused" = "paid") {
  await prepare(kind);
  click("limited-review");
  const summary = await ready("return-series");
  const left = kind === "paid" ? 2 : 3;
  const evidence = ["Accounts left in different periods over 3 renewals", restored + " (left " + (5 - left) + " renewals back)",
    "3 accounts became 2", "2 accounts became 1", "rose from 1 to 2", "2019-10-02", "2019-12-01"];
  for (const fact of evidence) expect(summary).toHaveTextContent(fact);
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: 2, previousFunding, staggeredPeriods: 3 });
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
  for (const fact of [...evidence, candidate, "Left at renewal " + left + " back.",
    kind === "paid" ? "Only USD 2.500000001 remains" : "4.000000001"]) {
    expect(message).toHaveTextContent(fact);
  }
  expect(writes()).toHaveLength(0);
}

async function submit(fault = "") {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const receipt = acknowledgement(request.action.operation);
    receipt.budget.limitNano = "5000000002";
    receipt.budget.restrictedFunding.accounts = 3;
    if (fault === "departure") {
      const rows = receipt.consents as { original: { reduction: { stepsBack: number } } }[];
      rows[2].original.reduction.stepsBack = 3;
    }
    return { generation: request.generation, result: {
      ...receipt, previousFunding, previousAccounts: 2,
      ...(fault === "mode" ? { remainingPeriods: 3 } : { staggeredPeriods: fault === "depth" ? 4 : 3 }),
      readmittedAccounts: [fault === "identity" ? restored : candidate],
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each(["paid", "unused"] as const)("R2700 grants the original %s account only after all three checks", async (kind) => {
  await decide(kind);
  await submit();
  expect(await ready("limited-active")).toHaveTextContent("3 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    staggeredPeriods: 3, previousAccounts: 2, previousFunding, readmittedAccounts: [candidate],
    confirmed: true, restrictDispatch: true,
  });
  for (const key of ["readmittedAccount", "singleGapPeriods", "remainingPeriods", "absentPeriods", "rejoinedPeriods", "groupReview"]) {
    expect(writes()[0]).not.toHaveProperty(key);
    expect(calls()[0]).not.toHaveProperty(key);
  }
});

it.each(["depth", "mode", "departure", "identity"])("R2700 requires rereading after a conflicting %s receipt", async (fault) => {
  await decide();
  await submit(fault);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  absent("return-series");
  expect(writes()).toHaveLength(1);
});

it("R2700 separates the last-return choices and verifies twelve approvals in Chinese", async () => {
  await prepare("paid", 12);
  for (const id of ["limited-readmit", "limited-readmit-paid", "limited-readmit-group", "return-absent", "return-single-gap", "return-remaining"]) {
    expect(el(id)).toBeDisabled();
    expect(el(id)).not.toBeChecked();
  }
  click("return-staggered");
  absent("return-depth");
  click("return-remaining");
  edit("return-depth", "2");
  expect(el("return-staggered")).toBeDisabled();
  click("return-remaining");
  click("return-staggered");
  expect(el("return-depth")).toHaveValue("");
  act(() => setLocale("zh-CN"));
  for (const value of ["2", "13"]) {
    edit("return-depth", value);
    expect(el("limited-review")).toBeDisabled();
    expect(el("return-depth")).toHaveAttribute("aria-invalid", "true");
  }
  edit("return-depth", "12");
  click("limited-review");
  const summary = await ready("return-series");
  for (const text of ["过去 12 次续期中，多户分批退出", "只可恢复最后一户的剩余额度",
    restored + "（从最近往前第 12 次续期时退出）", "2019-01-01", "2019-12-02"]) {
    expect(summary).toHaveTextContent(text);
  }
  expect(writes()).toHaveLength(0);
});

it.each(["Vault", "group"])("R2700 discards a pending decision on losing %s access", async (lost) => {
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
