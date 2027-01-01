import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";

const payer = "7".repeat(16);

async function open(kind: "paid" | "unused" = "paid") {
  await entry("restricted&paidLimit=1&continuation=group&returnPayer=all&singleGap=" + kind);
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-open");
  edit("limited-amount", "5.000000002");
  edit("limited-end", deadline);
  expect(el("return-single-gap")).not.toBeChecked();
  click("return-single-gap");
  expect(el("limited-review")).toBeDisabled();
  edit("return-depth", "3");
}

async function approve(kind: "paid" | "unused" = "paid") {
  await open(kind);
  click("limited-review");
  const summary = await ready("return-series");
  const lines = ["One account left 3 renewals ago", "All 2 accounts stayed", "3 accounts became 2", "2019-10-01", "2019-12-02"];
  for (const text of lines) expect(summary).toHaveTextContent(text);
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: 2, singleGapPeriods: 3 });
  absent("return-capacity");
  absent("omit-return-1");
  absent("limited-member-4");
  click("limited-member-1");
  click("limited-member-2");
  expect(el("limited-agree")).toBeDisabled();
  expect(el("limited-apply")).toBeDisabled();
  click("limited-member-3");
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  expect(el("limited-apply")).toBeEnabled();
  click("limited-apply");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const text of [...lines, payer, kind === "paid" ? "Only USD 2.500000001 remains" : "4.000000001"]) {
    expect(message).toHaveTextContent(text);
  }
  if (kind === "unused") expect(message).not.toHaveTextContent("Only USD 2.500000001 remains");
  expect(writes()).toHaveLength(0);
}

async function reply(fault = "") {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const receipt = acknowledgement(request.action.operation);
    receipt.budget.limitNano = "5000000002";
    receipt.budget.restrictedFunding.accounts = 3;
    if (fault === "date") {
      const rows = receipt.consents as { original: { reduction: { periods: { approvedAtMs: number }[] } } }[];
      rows[2].original.reduction.periods[1].approvedAtMs++;
    }
    return { generation: request.generation, result: {
      ...receipt, previousFunding: "6".repeat(64), previousAccounts: 2,
      ...(fault === "mode" ? { reviewedPeriods: 3 } : { singleGapPeriods: fault === "depth" ? 2 : 3 }),
      ...(fault === "single" ? { readmittedAccount: payer } : { readmittedAccounts: [payer] }),
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each(["paid", "unused"] as const)("requires every consent and preserves a %s personal limit through a single gap", async (kind) => {
  await approve(kind);
  await reply();
  expect(await ready("limited-active")).toHaveTextContent("3 approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    singleGapPeriods: 3, previousAccounts: 2, readmittedAccounts: [payer], confirmed: true, restrictDispatch: true,
  });
  for (const key of ["readmittedAccount", "absentPeriods", "reductions", "reviewedPeriods", "groupReview"]) {
    expect(writes()[0]).not.toHaveProperty(key);
    expect(calls()[0]).not.toHaveProperty(key);
  }
});

it.each(["mode", "depth", "single", "date"])("withdraws a mismatched receipt without replay (%s)", async (fault) => {
  await approve();
  await reply(fault);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  absent("limited-active");
  absent("limited-member-1");
  absent("return-series");
  expect(writes()).toHaveLength(1);
});

it("offers one explicit mode at a time and clears the length after switching", async () => {
  await open();
  for (const id of ["limited-readmit", "limited-readmit-paid", "limited-readmit-group", "return-absent"]) {
    expect(el(id)).not.toBeChecked();
    expect(el(id)).toBeDisabled();
  }
  for (const id of ["return-retained", "return-repeated", "return-rejoined"]) absent(id);
  for (const raw of ["", "1", "03", "13", "3 "]) {
    edit("return-depth", raw);
    expect(el("return-depth")).toHaveAttribute("aria-invalid", "true");
    expect(el("limited-review")).toBeDisabled();
  }
  click("return-single-gap");
  absent("return-depth");
  click("return-absent");
  expect(el("return-single-gap")).toBeDisabled();
  expect(el("return-depth")).toHaveValue("");
  click("return-absent");
  click("return-single-gap");
  expect(el("return-depth")).toHaveValue("");
  expect(calls()).toHaveLength(0);
});

it("shows the original departure in Chinese and discards all decisions on a Vault change", async () => {
  setLocale("zh-CN");
  await open();
  click("limited-review");
  expect(await ready("return-series")).toHaveTextContent("第 3 次续期时仅一户退出");
  click("limited-member-1");
  await act(async () => { vault.setState({ state: "locked", requiresUnlock: true }); });
  absent("return-series");
  absent("limited-member-1");
  absent("limited-apply");
  expect(writes()).toHaveLength(0);
});
