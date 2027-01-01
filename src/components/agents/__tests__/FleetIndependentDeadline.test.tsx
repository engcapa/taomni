import { act, fireEvent, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { absent, calls, click, confirm, deadline, edit, el, entry, invoke, ready, writes } from "./restrictedFundingFixture";

const period = 300_000;
function controlledClock() {
  const start = Date.now();
  const clock = vi.spyOn(Date, "now").mockReturnValue(start);
  return (offset: number) => clock.mockReturnValue(start + offset);
}

function personalOperations() {
  return invoke.mock.calls.flatMap(([, params]) => {
    const action = params?.request?.action;
    return action?.type === "independentLimit" ? [action.operation] : [];
  });
}

it("retires a completed comparison after expiry even when the clock rolls back", async () => {
  const advance = controlledClock();
  await entry();
  expect(el("limited-open")).toBeEnabled();
  advance(period);
  await act(async () => { setLocale("zh-CN"); });
  await ready("independent-error");
  absent("independent-result");
  advance(period - 1);
  await act(async () => { setLocale("en"); });
  absent("independent-result");
  absent("limited-open");
  click("independent-read");
  await ready("independent-result");
  expect(el("limited-open")).toBeEnabled();
});

it.each(["personal", "restricted"])("discards the original %s comparison before a delayed review click", async (mode) => {
  const advance = controlledClock();
  await entry(mode);
  if (mode === "personal") {
    click("direct-open-2");
    edit("direct-amount", "2.5");
    edit("direct-date", deadline);
  } else {
    click("limited-open");
    edit("limited-amount", "3.000000001");
    edit("limited-end", deadline);
  }
  // Simulate a suspended window. No timer or repaint precedes the click.
  advance(period);
  await act(async () => { click(mode === "personal" ? "direct-check" : "limited-review"); });
  expect([...personalOperations(), ...calls()]).toHaveLength(0);
  await ready("independent-error");
  absent("limited-editor");
  absent("direct-editor");
});

it.each(["personal", "restricted"])("stops a %s confirmation when its earlier comparison has ended", async (mode) => {
  const advance = controlledClock();
  await entry(mode);
  advance(90_000);
  if (mode === "personal") {
    click("direct-open-2");
    edit("direct-amount", "2.5");
    edit("direct-date", deadline);
    click("direct-check");
    await ready("direct-terms");
    click("direct-consent");
    click("direct-apply");
  } else {
    click("limited-open");
    edit("limited-amount", "3.000000001");
    edit("limited-end", deadline);
    click("limited-review");
    await ready("limited-member-1");
    click("limited-member-1");
    click("limited-member-2");
    click("limited-agree");
    click("limited-apply");
  }
  await screen.findByTestId("confirm-dialog-confirm");
  advance(period);
  await act(async () => { fireEvent.click(confirm()); });
  expect(writes()).toHaveLength(0);
  const ops = [...calls(), ...personalOperations()];
  expect(ops.some((row) => row.type === "confirm")).toBe(false);
  expect(ops.filter((row) => row.type === "cancel")).toHaveLength(1);
  await ready("independent-error");
  absent("independent-result");
  expect(screen.queryByTestId("confirm-dialog-message")).toBeNull();
});
