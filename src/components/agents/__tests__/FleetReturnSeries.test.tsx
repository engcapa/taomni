import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { invokeOrchestration } from "../../../stubs/commands/orchestration";
import {
  absent, acknowledgement, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes,
} from "./restrictedFundingFixture";

const paid = "7".repeat(16);
const unused = "9".repeat(16);

async function open() {
  await entry("restricted&paidLimit=1&continuation=1&returnPayer=all&previousCuts=1");
  click("limited-recheck");
  await ready("independent-result");
  click("limited-open");
  edit("limited-amount", "4.250000001");
  edit("limited-end", deadline);
  absent("return-depth");
  click("limited-readmit-group");
  expect(el("return-depth")).toHaveValue("");
}

async function decide(subset: boolean) {
  await open();
  edit("return-depth", "2");
  click("limited-review");
  expect(await ready("return-series")).toHaveTextContent("2 consecutive removals");
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: 1, reductions: 2 });
  const first = el("limited-member-2").parentElement;
  expect(first).toHaveTextContent("Removal 1");
  expect(first).toHaveTextContent("2019-12-01T00:00:00.000Z");
  expect(first).toHaveTextContent("2019-12-02T00:00:00.000Z");
  expect(first).toHaveTextContent("2.500000001");
  expect(el("limited-member-3").parentElement).toHaveTextContent("Removal 2");
  if (subset) {
    click("omit-return-1");
    expect(el("return-capacity")).toHaveTextContent("4.250000001");
    click("check-returns");
    expect(await ready("omitted-returns")).toHaveTextContent(paid);
    expect(el("limited-member-2").parentElement).toHaveTextContent("Removal 2");
    absent("limited-member-3");
  }
  click("limited-member-1");
  click("limited-member-2");
  if (!subset) click("limited-member-3");
  click("limited-agree");
  click("limited-apply");
  const dialog = await screen.findByTestId("confirm-dialog-message");
  expect(dialog).toHaveTextContent("2 consecutive removals");
  expect(dialog).toHaveTextContent(unused);
  expect(dialog).toHaveTextContent("2019-11-01T00:00:00.000Z");
  expect(dialog).toHaveTextContent("2019-11-02T00:00:00.000Z");
  if (subset) expect(dialog).not.toHaveTextContent("2019-12-02T00:00:00.000Z");
  expect(writes()).toHaveLength(0);
}

async function submit(subset: boolean, issue?: string) {
  invoke.mockImplementationOnce(async (_, { request }) => {
    const op = request.action.operation;
    const base = acknowledgement(op);
    base.budget.limitNano = "4250000001";
    base.budget.restrictedFunding.accounts = subset ? 2 : 3;
    const rows = base.consents as { original: { reduction: { stepsBack: number } } }[];
    if (issue === "date") rows[1].original.reduction.stepsBack = 1;
    return { generation: request.generation, result: { ...base, previousFunding: "6".repeat(64),
      ...(issue === "missing" ? {} : { reductions: issue === "count" ? 3 : 2 }),
      ...(subset ? { groupReview: "8".repeat(64) } : {}), readmittedAccounts: subset ? [unused] : [paid, unused],
    } };
  });
  await act(async () => { fireEvent.click(confirm()); });
}

it.each([false, true])("keeps both approvals and dates through confirmation (selected subset %s)", async (subset) => {
  await decide(subset);
  await submit(subset);
  expect(await ready("limited-active")).toHaveTextContent((subset ? 2 : 3) + " approved");
  expect(writes()).toHaveLength(1);
  const [op] = writes();
  expect(op).toMatchObject({ reductions: 2, readmittedAccounts: subset ? [unused] : [paid, unused] });
  expect(op.consents.at(-1).original.reduction.stepsBack).toBe(2);
  if (subset) expect(op.groupReview).toBe("8".repeat(64));
  else expect(op).not.toHaveProperty("groupReview");
});

it.each(["missing", "count", "date"])("does not replay funding on a mismatched %s in the receipt", async (issue) => {
  await decide(true);
  await submit(true, issue);
  expect(await ready("tools-error")).toHaveTextContent("could not be verified");
  expect(writes()).toHaveLength(1);
  absent("limited-active");
});

it("requires explicit unambiguous whole numbers and clears the value on leaving group review", async () => {
  await open();
  for (const wrong of ["0", "1", " 2", "02", "-2", "3.0", "7", "2e0", "٢"]) {
    edit("return-depth", wrong);
    expect(el("return-depth")).toHaveAttribute("aria-invalid", "true");
    expect(el("limited-review")).toBeDisabled();
  }
  expect(calls()).toHaveLength(0);
  edit("return-depth", "6");
  expect(el("limited-review")).toBeEnabled();
  click("limited-readmit-group");
  absent("return-depth");
  click("limited-readmit-group");
  expect(el("return-depth")).toHaveValue("");
  click("limited-review");
  await ready("limited-summary");
  absent("return-series");
  expect(calls()[0]).not.toHaveProperty("reductions");
});

it("renders both observations in the user's language without exposing the grant proof", async () => {
  await open();
  act(() => setLocale("zh-CN"));
  edit("return-depth", "2");
  click("limited-review");
  expect(await ready("return-series")).toHaveTextContent("连续 2 次退出");
  expect(el("limited-member-3").parentElement).toHaveTextContent("第 2 次退出");
  expect(el("limited-editor")).not.toHaveTextContent("c".repeat(64));
});

it.each(["missing", "overlap", "order", "future", "late", "invalid", "extra", "empty", "gap", "unrequested"])(
  "refuses %s reduction information before displaying any funding decision", async (issue) => {
    await open();
    if (issue !== "unrequested") edit("return-depth", "2");
    invoke.mockImplementation(async (cmd, args) => {
      const response = await invokeOrchestration(cmd, args) as { result?: {
        status: string; consents: { original: { reduction?: Record<string, unknown> } }[];
      } };
      if (response.result?.status === "review") {
        const [, a, b] = response.result.consents;
        const recent = a.original.reduction!;
        const older = b.original.reduction!;
        if (issue === "missing") delete b.original.reduction;
        if (issue === "overlap") older.approvedAtMs = recent.closedAtMs;
        if (issue === "order") [older.stepsBack, recent.stepsBack] = [recent.stepsBack, older.stepsBack];
        if (issue === "future") recent.approvedAtMs = Date.UTC(2090, 0, 1);
        if (issue === "late") older.closedAtMs = Number(older.approvedAtMs) + 1;
        if (issue === "invalid") recent.stepsBack = "1";
        if (issue === "extra") older.hidden = true;
        if (issue === "empty") older.closedAtMs = 0;
        if (issue === "gap") b.original.reduction = { ...recent };
        if (issue === "unrequested") a.original.reduction = { stepsBack: 1, closedAtMs: 101, approvedAtMs: 102 };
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
