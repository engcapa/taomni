import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";

const member = "7".repeat(16);
const other = "9".repeat(16);
const current = "e".repeat(16);

async function choose() {
  await entry("restricted&paidLimit=1&continuation=group&returnPayer=all&repeatedReturn=1");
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
  for (const invalid of ["3", "05", "13", "-5"]) {
    edit("return-depth", invalid);
    expect(el("limited-review")).toBeDisabled();
  }
  edit("return-depth", "5");
}

async function decide(subset: boolean) {
  await choose();
  click("limited-review");
  const series = await ready("return-series");
  expect(series).toHaveTextContent(current + " (left 2 renewals back)");
  expect(series).toHaveTextContent(current + " (left 5 renewals back)");
  expect(series).toHaveTextContent("2019-09-01");
  expect(series).toHaveTextContent("4 accounts became 1");
  expect(series).toHaveTextContent("rose from 1 to 2");
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: 2, repeatedPeriods: 5 });
  for (const key of ["reviewedPeriods", "reductions", "rejoinedPeriods"]) expect(calls()[0]).not.toHaveProperty(key);
  if (subset) {
    click("omit-return-1");
    click("check-returns");
    expect(await ready("omitted-returns")).toHaveTextContent(member);
    expect(el("return-series")).toHaveTextContent(current);
    absent("limited-member-4");
  }
  for (const index of subset ? [1, 2, 3] : [1, 2, 3, 4]) click("limited-member-" + index);
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  for (const fact of [current, other, "left 2 renewals back", "left 5 renewals back", "2019-08-01", "2019-12-01", "2019-11-02"]) {
    expect(dialog).toHaveTextContent(fact);
  }
  expect(writes()).toHaveLength(0);
}

async function submit(subset: boolean, fault?: string) {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.limitNano = "5000000002";
    result.budget.restrictedFunding.accounts = subset ? 3 : 4;
    if (fault === "identity" || fault === "earlier") {
      const rows = result.consents as Array<{ original: { reduction: { periods: { rejoined: { accountAlias: string }[] }[] } } }>;
      rows[2].original.reduction.periods[fault === "earlier" ? 3 : 0].rejoined[0].accountAlias = "1".repeat(16);
    }
    return { generation: request.generation, result: {
      ...result, previousFunding: "6".repeat(64), previousAccounts: 2,
      ...(fault === "missing" ? {} : { repeatedPeriods: fault === "depth" ? 6 : 5 }),
      ...(fault === "mode" ? { rejoinedPeriods: 5 } : {}),
      ...(subset ? { groupReview: "8".repeat(64) } : {}),
      readmittedAccounts: subset ? [other] : [member, other],
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each([false, true])("retains both absences of the same payer through confirmation and narrowing (%s)", async (subset) => {
  await decide(subset);
  await submit(subset);
  expect(await ready("limited-active")).toHaveTextContent((subset ? 3 : 4) + " approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    previousAccounts: 2, repeatedPeriods: 5, readmittedAccounts: subset ? [other] : [member, other],
  });
});

it.each(["missing", "depth", "mode", "identity", "earlier"])("does not retry after a mismatched %s receipt", async (fault) => {
  await decide(true);
  await submit(true, fault);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  expect(writes()).toHaveLength(1);
  absent("limited-active");
});

it("drops depth between distinct histories and describes two separate absences in Chinese", async () => {
  await choose();
  click("return-retained");
  expect(el("return-repeated")).not.toBeChecked();
  expect(el("return-depth")).toHaveValue("");
  edit("return-depth", "3");
  click("return-repeated");
  expect(el("return-retained")).not.toBeChecked();
  expect(el("return-depth")).toHaveValue("");
  for (const invalid of ["3", "05", "13", "-5"]) {
    edit("return-depth", invalid);
    expect(el("limited-review")).toBeDisabled();
  }
  edit("return-depth", "5");
  act(() => setLocale("zh-CN"));
  click("limited-review");
  expect(await ready("return-series")).toHaveTextContent("出资人从 1 户增至 2 户");
  expect(el("return-series")).toHaveTextContent("第 2 次续期时退出");
  expect(el("return-series")).toHaveTextContent("第 5 次续期时退出");
  expect(writes()).toHaveLength(0);
});

it("does not carry the original approval into a locked Vault", async () => {
  await decide(false);
  await act(async () => { vault.setState({ state: "locked", requiresUnlock: true }); });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(writes()).toHaveLength(0);
});
