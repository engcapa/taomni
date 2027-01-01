import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { useVaultStore as vault } from "../../../stores/vaultStore";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";

const paid = "7".repeat(16);
const unused = "9".repeat(16);
const current = "e".repeat(16);
const windowFacts = [
  "Reviewed 5 renewals", "remaining balance only once",
  paid + " (earlier exit at renewal 3, latest exit at renewal 1, still absent)",
  paid + " (earlier exit at renewal 5, latest exit at renewal 1, still absent)",
  current + " (earlier exit at renewal 5, currently contributing)", "2019-08-01", "2019-12-02",
];
const choices = ["all", "keep paid", "keep unused", "sole"] as const;
type Choice = typeof choices[number];
const narrowed = (which: Choice) => which === "keep paid" || which === "keep unused";
const kept = (which: Choice) => which === "all" ? [paid, unused] : [which === "keep unused" ? unused : paid];
type Rows = { original: { reduction: { stepsBack: number; periods: {
  pastReturns: { accountAlias: string; leftStepsBack: number; latestExit?: number }[];
}[] } } }[];

async function open(single = false, depth?: 8 | 12) {
  await entry("restricted&paidLimit=1&continuation=group&returnPayer=all&absentReturn=" + (depth === 12 ? "extended&reviewDuration=12" : depth === 8 ? "extended" : single ? "single" : "1"));
  click("limited-recheck");
  await ready("limited-original-group");
  click("limited-open");
  edit("limited-amount", "5.000000002");
  edit("limited-end", deadline);
  expect(el("return-absent")).not.toBeChecked();
  click("return-absent");
  expect(el("limited-review")).toBeDisabled();
  for (const name of ["limited-readmit", "limited-readmit-paid", "limited-readmit-group"]) {
    expect(el(name)).toBeDisabled();
    expect(el(name)).not.toBeChecked();
  }
  for (const name of ["return-retained", "return-rejoined", "return-repeated"]) absent(name);
  edit("return-depth", "5");
}

async function review(which: Choice) {
  await open(which === "sole");
  click("limited-review");
  const series = await ready("return-series");
  for (const fact of windowFacts) expect(series).toHaveTextContent(fact);
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: 2, absentPeriods: 5 });
  for (const key of ["repeatedPeriods", "rejoinedPeriods", "reviewedPeriods", "reductions"]) {
    expect(calls()[0]).not.toHaveProperty(key);
  }
  if (which === "sole") {
    absent("omit-return-1");
    absent("return-capacity");
  } else {
    expect(el("return-capacity")).toHaveTextContent("The full group can cover up to USD 8.750000003");
    absent("check-returns");
  }
  if (narrowed(which)) {
    click("limited-member-1");
    click(which === "keep paid" ? "omit-return-2" : "omit-return-1");
    absent("limited-member-1");
    expect(el("limited-apply")).toBeDisabled();
    expect(el("return-capacity")).toHaveTextContent(which === "keep paid" ? "7.500000003" : "6.250000002");
    click("check-returns");
    expect(await ready("omitted-returns")).toHaveTextContent(which === "keep paid" ? unused : paid);
    expect(el("limited-member-1")).not.toBeChecked();
    expect(calls().at(-1)).toMatchObject({ type: "narrowReadmission", readmittedAccounts: kept(which) });
    for (const fact of windowFacts) expect(el("return-series")).toHaveTextContent(fact);
  }
  if (which !== "all") absent("limited-member-4");
  for (const index of which === "all" ? [1, 2, 3, 4] : [1, 2, 3]) click("limited-member-" + index);
  expect(el("limited-apply")).toBeDisabled();
  click("limited-agree");
  click("limited-apply");
  const message = await screen.findByTestId("confirm-dialog-message");
  for (const fact of [...windowFacts, ...kept(which)]) expect(message).toHaveTextContent(fact);
  if (which !== "keep unused") {
    expect(message).toHaveTextContent("Earlier charges across 2 periods and 3 turns");
    expect(message).toHaveTextContent("Only USD 2.500000001 remains");
  }
  expect(writes()).toHaveLength(0);
}

async function submit(which: Choice, fault?: string) {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const result = acknowledgement(request.action.operation);
    result.budget.limitNano = "5000000002";
    result.budget.restrictedFunding.accounts = which === "all" ? 4 : 3;
    const point = (result.consents as Rows)[2].original.reduction;
    if (fault === "alias") point.periods[3].pastReturns[0].accountAlias = unused;
    if (fault === "exit") point.periods[1].pastReturns[0].latestExit = 2;
    if (fault === "swap") point.periods[3].pastReturns.reverse();
    return { generation: request.generation, result: {
      ...result, previousFunding: "6".repeat(64), previousAccounts: 2,
      ...(fault === "missing" ? {} : { absentPeriods: fault === "depth" ? 6 : 5 }),
      ...(fault === "old mode" ? { repeatedPeriods: 5 } : {}),
      ...(narrowed(which) ? { groupReview: "8".repeat(64) } : {}),
      ...(fault === "single" ? { readmittedAccount: kept(which)[0] } : { readmittedAccounts: kept(which) }),
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each([...choices])("requires the exact full history before making one decision (%s)", async (which) => {
  await review(which);
  await submit(which);
  expect(await ready("limited-active")).toHaveTextContent((which === "all" ? 4 : 3) + " approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({
    previousAccounts: 2, absentPeriods: 5, readmittedAccounts: kept(which), confirmed: true, restrictDispatch: true,
  });
  expect(writes()[0]).not.toHaveProperty("readmittedAccount");
  expect(writes()[0]).not.toHaveProperty("repeatedPeriods");
  if (narrowed(which)) expect(writes()[0].groupReview).toBe("8".repeat(64));
  else expect(writes()[0]).not.toHaveProperty("groupReview");
});

it.each(["missing", "depth", "old mode", "alias", "exit", "swap", "single"])(
  "shows an uncertain result for a changed %s receipt and never replays it", async (fault) => {
    await review("keep unused");
    await submit("keep unused", fault);
    expect(await ready("tools-error")).toHaveTextContent("could not be verified");
    expect(writes()).toHaveLength(1);
    absent("limited-active");
  },
);

it.each(["exit", "pair", "unknown member", "inconsistent copy"])(
  "rejects a changed %s even before a user can omit the affected row", async (fault) => {
    await open();
    invoke.mockImplementation(async (cmd, args) => {
      const response = await invokeOrchestration(cmd, args) as { result?: { status: string; consents: Rows } };
      if (response.result?.status === "review") {
        const point = response.result.consents[3].original.reduction;
        if (fault === "exit") point.stepsBack = 1;
        if (fault === "pair") point.periods[3].pastReturns[0].leftStepsBack = 3;
        if (fault === "unknown member") point.periods[1].pastReturns[0].accountAlias = unused;
        if (fault === "inconsistent copy") delete point.periods[3].pastReturns[0].latestExit;
      }
      return response;
    });
    click("limited-review");
    await ready("limited-error");
    absent("limited-member-1");
    absent("return-series");
    expect(writes()).toHaveLength(0);
  },
);

it.each([8, 12] as const)("keeps all %i periods visible after narrowing and revokes the review on lock", async (depth) => {
  await open(false, depth);
  edit("return-depth", "7");
  expect(el("limited-review")).toBeEnabled();
  edit("return-depth", String(depth));
  click("limited-review");
  const series = await ready("return-series");
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: 2, absentPeriods: depth });
  expect(series).toHaveTextContent(`Reviewed ${depth} renewals`);
  expect(series).toHaveTextContent(`earlier exit at renewal ${depth - 2}, latest exit at renewal ${depth - 4}, still absent`);
  expect(series).toHaveTextContent(`earlier exit at renewal ${depth}, currently contributing`);
  click("limited-member-1");
  click("omit-return-1");
  click("check-returns");
  expect(await ready("omitted-returns")).toHaveTextContent(paid);
  expect(el("limited-member-1")).not.toBeChecked();
  expect(el("return-series")).toHaveTextContent(`earlier exit at renewal ${depth}, latest exit at renewal ${depth - 4}, still absent`);
  await act(async () => { vault.setState({ state: "locked", requiresUnlock: true }); });
  absent("return-series");
  expect(writes()).toHaveLength(0);
});

it("requires a fresh depth for each review mode and explains the distinct exits in Chinese", async () => {
  await open();
  click("return-absent");
  absent("return-depth");
  click("limited-readmit-group");
  expect(el("return-absent")).toBeDisabled();
  expect(el("return-depth")).toHaveValue("");
  click("return-repeated");
  edit("return-depth", "4");
  click("limited-readmit-group");
  click("return-absent");
  act(() => setLocale("zh-CN"));
  expect(el("return-depth")).toHaveValue("");
  expect(el("return-depth").parentElement).toHaveTextContent("连续 3 至 12 次续期");
  for (const invalid of ["2", "05", "13", "3.5", "-5"]) {
    edit("return-depth", invalid);
    expect(el("limited-review")).toBeDisabled();
    expect(el("return-depth")).toHaveAttribute("aria-invalid", "true");
  }
  edit("return-depth", "5");
  click("limited-review");
  expect(await ready("return-series")).toHaveTextContent("共核对 5 次续期");
  expect(el("return-series")).toHaveTextContent("先前在第 3 次退出，最近在第 1 次退出，目前仍缺席");
  expect(el("return-series")).toHaveTextContent("先前在第 5 次退出，目前仍在出资");
  expect(writes()).toHaveLength(0);
});

it("cancels the original ticket after Escape without touching the previous period", async () => {
  await open();
  click("limited-review");
  const row = await ready("limited-member-1");
  fireEvent.keyDown(row, { key: "Escape", isComposing: true });
  expect(el("limited-close")).toBeEnabled();
  fireEvent.keyDown(row, { key: "Escape" });
  await waitFor(() => expect(calls().at(-1)).toEqual({ type: "cancel", ticket: calls()[1].ticket }));
  absent("limited-editor");
  expect(writes()).toHaveLength(0);
});

it("revokes a narrowed choice on Vault lock before any write", async () => {
  await review("keep paid");
  await act(async () => { vault.setState({ state: "locked", requiresUnlock: true }); });
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
  expect(writes()).toHaveLength(0);
});
