import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";

const paid = "7".repeat(16);
const unused = "9".repeat(16);

async function begin() {
  await entry("restricted&paidLimit=1&continuation=1&returnPayer=all&unchangedGroup=1");
  click("limited-recheck");
  await ready("independent-result");
  click("limited-open");
  edit("limited-amount", "4.250000001");
  edit("limited-end", deadline);
  absent("return-retained");
  click("limited-readmit-group");
  expect(el("return-retained")).not.toBeChecked();
}

async function open() {
  await begin();
  click("return-retained");
  expect(el("limited-review")).toBeDisabled();
  edit("return-depth", "2");
}

async function decide(subset: boolean) {
  await open();
  click("limited-review");
  expect(await ready("return-series")).toHaveTextContent("All 3 accounts stayed");
  expect(el("return-series")).toHaveTextContent("3 accounts became 1");
  expect(el("return-series")).toHaveTextContent("2019-11-02T00:00:00.000Z");
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: 1, reviewedPeriods: 2 });
  expect(calls()[0]).not.toHaveProperty("reductions");
  for (const i of [2, 3]) {
    expect(el("limited-member-" + i).parentElement).toHaveTextContent("Left at renewal 1 back");
  }
  if (subset) {
    click("omit-return-1");
    click("check-returns");
    expect(await ready("omitted-returns")).toHaveTextContent(paid);
    expect(el("return-series")).toHaveTextContent("All 3 accounts stayed");
    absent("limited-member-3");
  }
  click("limited-member-1");
  click("limited-member-2");
  if (!subset) click("limited-member-3");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent("All 3 accounts stayed");
  expect(dialog).toHaveTextContent("2019-12-01T00:00:00.000Z");
  expect(dialog).toHaveTextContent("2019-11-02T00:00:00.000Z");
  expect(dialog).toHaveTextContent(unused);
  expect(writes()).toHaveLength(0);
}

async function submit(subset: boolean, issue?: string) {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const op = request.action.operation;
    const base = acknowledgement(op);
    base.budget.limitNano = "4250000001";
    base.budget.restrictedFunding.accounts = subset ? 2 : 3;
    if (issue === "approval") {
      const rows = base.consents as Array<{ original: { reduction: { periods: { approvedAtMs: number }[] } } }>;
      rows[1].original.reduction.periods[1].approvedAtMs++;
    }
    return { generation: request.generation, result: { ...base, previousFunding: "6".repeat(64),
      ...(issue === "missing" ? {} : { reviewedPeriods: issue === "length" ? 3 : 2 }),
      ...(issue === "mode" ? { reductions: 2 } : {}),
      ...(subset ? { groupReview: "8".repeat(64) } : {}),
      readmittedAccounts: subset ? [unused] : [paid, unused],
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each([false, true])("binds all periods through a fresh decision, including a selection change (%s)", async (subset) => {
  await decide(subset);
  await submit(subset);
  expect(await ready("limited-active")).toHaveTextContent((subset ? 2 : 3) + " approved");
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ reviewedPeriods: 2, readmittedAccounts: subset ? [unused] : [paid, unused] });
  expect(writes()[0]).not.toHaveProperty("reductions");
  expect(writes()[0].consents.at(-1).original.reduction.periods[1]).toMatchObject({ before: 3, after: 3 });
});

it.each(["missing", "mode", "length", "approval"])("does not replay an uncertain %s receipt", async (issue) => {
  await decide(true);
  await submit(true, issue);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  expect(writes()).toHaveLength(1);
  absent("limited-active");
});

it("clears the count when switching between reduction and interval reviews", async () => {
  await begin();
  edit("return-depth", "2");
  click("return-retained");
  for (const wrong of ["", "13", "0", "-2", "2.0", " 2", "02"]) {
    edit("return-depth", wrong);
    expect(el("return-depth")).toHaveAttribute("aria-invalid", "true");
    expect(el("limited-review")).toBeDisabled();
  }
  edit("return-depth", "6");
  expect(el("limited-review")).toBeEnabled();
  click("return-retained");
  expect(el("return-depth")).toHaveValue("");
  expect(el("limited-review")).toBeEnabled();
  click("return-retained");
  click("limited-readmit-group");
  absent("return-retained");
  click("limited-readmit-group");
  expect(el("return-retained")).not.toBeChecked();
  expect(calls()).toHaveLength(0);
});

it("shows the actual stable and reduced groups in Chinese", async () => {
  await open();
  act(() => setLocale("zh-CN"));
  click("limited-review");
  expect(await ready("return-series")).toHaveTextContent("3 户全部保留");
  expect(el("return-series")).toHaveTextContent("从 3 户减至 1 户");
  expect(writes()).toHaveLength(0);
});

it.each(["missing", "empty", "length", "extra", "invented", "order", "reused", "wrongExit", "stale", "isolation"])(
  "rejects %s history before displaying a choice", async (issue) => {
    await open();
    invoke.mockImplementation(async (cmd, args) => {
      const response = await invokeOrchestration(cmd, args) as { result?: {
        status: string; consents: Array<{ original: { reduction: {
          stepsBack: number; periods?: Record<string, unknown>[];
        } } }>;
      } };
      if (response.result?.status === "review") {
        const [, first, last] = response.result.consents;
        const point = last.original.reduction;
        const periods = point.periods!;
        if (issue === "missing") delete point.periods;
        if (issue === "empty") periods.length = 0;
        if (issue === "length") periods.pop();
        if (issue === "extra") periods[1].unknown = "ignore";
        if (issue === "invented") periods[1].before = 4;
        if (issue === "order") periods.reverse();
        if (issue === "reused") first.original.reduction.periods![0] = periods[1];
        if (issue === "wrongExit") point.stepsBack = 2;
        if (issue === "stale") periods[1].approvedAtMs = 0;
        if (issue === "isolation") periods[1].approvedAtMs = Date.UTC(2019, 10, 3);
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
