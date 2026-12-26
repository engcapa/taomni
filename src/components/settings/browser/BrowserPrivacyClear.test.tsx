import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, afterEach, expect, it, vi } from "vitest";
import { BrowserPrivacyClear } from "./BrowserPrivacyClear";
const api = vi.hoisted(() => ({ privacyTargets: vi.fn(), privacyReview: vi.fn(), privacyApply: vi.fn() }));
vi.mock("../../../lib/ipc/browserPrivacy", async (load) => ({
  ...(await load<typeof import("../../../lib/ipc/browserPrivacy")>()),
  ...api,
}));
beforeEach(() => {
  Object.values(api).forEach((fn) => fn.mockReset());
  api.privacyTargets.mockResolvedValue({
    current: "a",
    revision: 9,
    identities: [
      ["a", "First"],
      ["b", "Other"],
    ],
  });
});
afterEach(cleanup);
const click = (id: string) => fireEvent.click(screen.getByTestId(id));
it("freezes only the visible set, requires independent confirmation of all-time engine cleanup, and retries failed pairs only", async () => {
  const native = { identityId: "b", category: "cookies" };
  const p = {
    token: "one",
    range: "hour",
    since: 55,
    until: 66,
    broader: true,
    pairs: [{ identityId: "a", category: "history" }, native],
  };
  const retry = { ...p, token: "two", pairs: [native] };
  api.privacyReview.mockResolvedValue(p);
  api.privacyApply
    .mockResolvedValueOnce({
      cleared: [p.pairs[0]],
      failed: [{ pair: native, reason: "engine-failed" }],
      retry,
    })
    .mockResolvedValueOnce({ cleared: [native], failed: [], retry: null });
  render(<BrowserPrivacyClear />);
  click("browser-privacy-open");
  await screen.findByTestId("browser-privacy-range");
  expect(screen.getAllByTestId("browser-privacy-identity")[0]).toBeChecked();
  expect(screen.getAllByTestId("browser-privacy-identity")[1]).not.toBeChecked();
  expect(
    screen
      .getAllByTestId("browser-privacy-category")
      .filter((el) => (el as HTMLInputElement).checked)
      .map((el) => el.dataset.category),
  ).toEqual(["history", "cookies", "cache"]);
  click("browser-privacy-all-identities");
  click("browser-privacy-review");
  await screen.findByTestId("browser-privacy-summary");
  expect(api.privacyReview).toHaveBeenCalledWith({
    revision: 9,
    identities: ["a", "b"],
    categories: ["history", "cookies", "cache"],
    range: "hour",
  });
  expect(screen.getByTestId("browser-privacy-apply")).toBeDisabled();
  expect(api.privacyApply).not.toHaveBeenCalled();
  click("browser-privacy-wider");
  click("browser-privacy-apply");
  await screen.findByTestId("browser-privacy-retry");
  expect(api.privacyApply).toHaveBeenCalledWith("one", true);
  click("browser-privacy-retry");
  expect(screen.getByTestId("browser-privacy-summary")).toHaveAttribute("data-count", "1");
  expect(screen.getByTestId("browser-privacy-summary")).not.toHaveTextContent("First");
  expect(screen.getByTestId("browser-privacy-apply")).toBeDisabled();
  click("browser-privacy-wider");
  click("browser-privacy-apply");
  await waitFor(() =>
    expect(screen.getByTestId("browser-privacy-results")).toHaveAttribute("data-failed", "0"),
  );
  expect(api.privacyApply).toHaveBeenLastCalledWith("two", true);
});
it("cancel does not clear; a stale review can reload the actual directory instead of assuming success", async () => {
  render(<BrowserPrivacyClear />);
  click("browser-privacy-open");
  await screen.findByTestId("browser-privacy-range");
  click("browser-privacy-cancel");
  expect(api.privacyApply).not.toHaveBeenCalled();
  api.privacyReview.mockRejectedValueOnce(new Error("stale"));
  click("browser-privacy-open");
  await screen.findByTestId("browser-privacy-range");
  click("browser-privacy-review");
  await screen.findByTestId("browser-privacy-reload");
  click("browser-privacy-reload");
  await waitFor(() => expect(api.privacyTargets).toHaveBeenCalledTimes(3));
  expect(api.privacyApply).not.toHaveBeenCalled();
});

it("locks the interval during review and displays the Core interval on review and retry", async () => {
  let deliver!: (review: unknown) => void;
  api.privacyReview.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        deliver = resolve;
      }),
  );
  render(<BrowserPrivacyClear />);
  click("browser-privacy-open");
  const select = await screen.findByTestId("browser-privacy-range");
  for (const el of screen.getAllByTestId("browser-privacy-category")) {
    if (["cookies", "cache"].includes(el.dataset.category!)) fireEvent.click(el);
  }
  fireEvent.change(select, { target: { value: "all" } });
  const allTime = select.querySelector('option[value="all"]')!.textContent!;
  click("browser-privacy-review");
  expect(api.privacyReview).toHaveBeenCalledWith({
    revision: 9,
    identities: ["a"],
    categories: ["history"],
    range: "all",
  });
  expect(select).toBeDisabled();
  // Even a queued input event cannot change the interval bound to the token.
  fireEvent.change(select, { target: { value: "hour" } });
  const pair = { identityId: "a", category: "history" };
  const frozen = {
    token: "original",
    range: "all",
    since: 0,
    until: Date.now(),
    broader: false,
    pairs: [pair],
  };
  deliver(frozen);
  expect(await screen.findByTestId("browser-privacy-summary")).toHaveTextContent(allTime);
  api.privacyApply.mockResolvedValueOnce({
    cleared: [],
    failed: [{ pair, reason: "busy" }],
    retry: { ...frozen, token: "retry" },
  });
  click("browser-privacy-apply");
  await screen.findByTestId("browser-privacy-retry");
  expect(api.privacyApply).toHaveBeenCalledWith("original", false);
  click("browser-privacy-retry");
  expect(screen.getByTestId("browser-privacy-summary")).toHaveTextContent(allTime);
});
