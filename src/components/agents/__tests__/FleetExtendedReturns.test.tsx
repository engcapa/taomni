import { expect, it } from "vitest";
import { absent, calls, click, deadline, edit, el, entry, ready, writes } from "./restrictedFundingFixture";

it.each([
  { mode: "retained", param: "unchangedGroup", field: "reviewedPeriods", active: 1 },
  { mode: "rejoined", param: "partialReturn", field: "rejoinedPeriods", active: 2 },
  { mode: "repeated", param: "repeatedReturn", field: "repeatedPeriods", active: 2 },
])("rechecks all eight $mode renewals after narrowing a group", async ({ mode, param, field, active }) => {
  const source = active === 1 ? "1" : "group";
  await entry("restricted&paidLimit=1&continuation=" + source + "&returnPayer=all&" + param + "=1&reviewDuration=8");
  click("limited-recheck");
  await ready(active === 1 ? "independent-result" : "limited-original-group");
  click("limited-open");
  edit("limited-amount", active === 1 ? "4.250000001" : "5.000000002");
  edit("limited-end", deadline);
  click("limited-readmit-group");
  edit("return-depth", "7");
  expect(el("limited-review")).toBeDisabled();
  click("return-" + mode);
  expect(el("return-depth")).toHaveValue("");
  for (const wrong of ["9", "08", "8.0"]) {
    edit("return-depth", wrong);
    expect(el("limited-review")).toBeDisabled();
  }
  edit("return-depth", "7");
  expect(el("limited-review")).toBeEnabled();
  edit("return-depth", "8");
  click("limited-review");
  const series = await ready("return-series");
  expect(calls()[0]).toMatchObject({ type: "readmitGroup", previousAccounts: active, [field]: 8 });
  for (const month of ["05", "06", "07", "08", "09", "10", "11", "12"]) {
    expect(series).toHaveTextContent("2019-" + month + "-01");
  }
  if (active === 2) expect(series).toHaveTextContent("left 8 renewals back");
  if (mode === "repeated") expect(series).toHaveTextContent("left 5 renewals back");
  click("limited-member-1");
  click("omit-return-1");
  click("check-returns");
  await ready("omitted-returns");
  expect(el("return-series").textContent).toContain("2019-05-01");
  expect(el("limited-member-1")).not.toBeChecked();
  absent("limited-member-" + (active + 2));
  expect(el("limited-apply")).toBeDisabled();
  expect(writes()).toHaveLength(0);
});
