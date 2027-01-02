import { useState } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { FleetReturnChoice, noReturn } from "../FleetReturnChoice";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";

const restored = "e".repeat(16);
const candidate = "7".repeat(16);
const previousFunding = "6".repeat(64);
const summary = "One original account is still absent after 5 renewals";

async function prepare(kind: "last-paid" | "last-unused" | "1", depth = 5) {
  await entry("restricted&paidLimit=1&continuation=group&returnPayer=all&repeatedReturn=" + kind
    + (depth === 5 ? "" : "&reviewDuration=" + depth));
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-open");
  edit("limited-amount", "5.000000002");
  edit("limited-end", deadline);
  absent("return-repeated");
  click("limited-readmit-group");
  expect(el("return-repeated")).not.toBeChecked();
  click("return-repeated");
  expect(el("limited-review")).toBeDisabled();
  edit("return-depth", String(depth));
  click("limited-review");
  return ready("return-series");
}

async function decide(kind: "last-paid" | "last-unused" = "last-paid") {
  const series = await prepare(kind);
  const facts = [summary, "3 accounts became 1", restored + " (left 2 renewals back)", restored + " (left 5 renewals back)"];
  for (const fact of facts) expect(series).toHaveTextContent(fact);
  absent("omit-return-1");
  absent("return-capacity");
  absent("limited-member-4");
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: 2, previousFunding, repeatedPeriods: 5 });
  click("limited-member-1");
  click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  click("limited-member-3");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const fact of [...facts, candidate, "Left at renewal 5 back.",
    kind === "last-paid" ? "Only USD 2.500000001 remains" : "4.000000001"]) {
    expect(dialog).toHaveTextContent(fact);
  }
  expect(writes()).toHaveLength(0);
}

async function submit(fault = "") {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const receipt = acknowledgement(request.action.operation);
    receipt.budget.limitNano = "5000000002";
    receipt.budget.restrictedFunding.accounts = 3;
    if (fault === "balance") {
      const consents = receipt.consents as { original: { earlier: { remainingNano: string } } }[];
      consents[2].original.earlier.remainingNano = "2500000002";
    }
    return { generation: request.generation, result: {
      ...receipt, previousFunding, previousAccounts: 2, repeatedPeriods: fault === "depth" ? 4 : 5,
      readmittedAccounts: [fault === "identity" ? restored : candidate],
      ...(fault === "subset" ? { groupReview: "8".repeat(64) } : {}),
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each(["last-paid", "last-unused"] as const)("R2789 requires all three new consents for %s", async (kind) => {
  await decide(kind);
  await submit();
  expect(await ready("limited-active")).toHaveTextContent("3 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    repeatedPeriods: 5, previousAccounts: 2, previousFunding, readmittedAccounts: [candidate],
    confirmed: true, restrictDispatch: true,
  });
  for (const key of ["readmittedAccount", "singleGapPeriods", "remainingPeriods", "staggeredPeriods", "groupReview"]) {
    expect(writes()[0]).not.toHaveProperty(key);
    expect(calls()[0]).not.toHaveProperty(key);
  }
});

it.each(["identity", "depth", "balance", "subset"])("R2789 rejects a conflicting %s receipt without resending", async (fault) => {
  await decide();
  await submit(fault);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  absent("return-series");
  expect(writes()).toHaveLength(1);
});

it("R2789 preserves the distinction between one remaining and one selected account", async () => {
  const series = await prepare("1");
  expect(series).not.toHaveTextContent(summary);
  click("omit-return-1");
  click("check-returns");
  expect(await ready("omitted-returns")).toHaveTextContent(candidate);
  expect(el("return-series")).not.toHaveTextContent(summary);
});

it("R2789 shows the full interval and last original payer in Chinese", async () => {
  const series = await prepare("last-paid", 12);
  act(() => setLocale("zh-CN"));
  for (const text of ["过去 12 次续期后，原组只剩最后一户未回归", "2019-01-01", "2019-12-02"]) {
    expect(series).toHaveTextContent(text);
  }
  expect(writes()).toHaveLength(0);
});

it("R2789 drops every approval after Vault lock", async () => {
  await decide();
  const old = confirm();
  await act(async () => { vault.setState({ state: "locked", requiresUnlock: true }); });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  absent("return-series");
  fireEvent.click(old);
  expect(writes()).toHaveLength(0);
});

it("R2789 exposes only an explicit repeated review with six payers and clears its depth", () => {
  function Choice() {
    const [choice, change] = useState(noReturn);
    return <FleetReturnChoice active={6} mayReadmit choice={choice} change={change} validDepth={false} />;
  }
  render(<Choice />);
  absent("limited-readmit-group");
  expect(el("return-repeated")).not.toBeChecked();
  click("return-repeated");
  expect(el("return-remaining")).toBeDisabled();
  absent("return-retained");
  absent("return-rejoined");
  edit("return-depth", "6");
  click("return-repeated");
  absent("return-depth");
  click("return-remaining");
  expect(el("return-depth")).toHaveValue("");
  expect(el("return-repeated")).toBeDisabled();
});
