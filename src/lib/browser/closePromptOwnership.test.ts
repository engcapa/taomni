import { afterEach, expect, it } from "vitest";
import { cancelOwnedLeaveConfirmation, closeLeavePrompt, requestLeaveConfirmation,
  submitBrowserLeaveDecision, useBrowserLeavePromptStore, type BrowserLeavePromptRequest } from "./closePromptStore";
const request = (): BrowserLeavePromptRequest => ({
  intent: "switch", reloadCount: 1, leave: [], generic: false, platformLeaveSupported: true,
});
afterEach(closeLeavePrompt);
it("revoking one Settings editor cancels precisely its pending decision", async () => {
  const old = request(), other = request();
  const original = requestLeaveConfirmation(old);
  cancelOwnedLeaveConfirmation(other);
  expect(useBrowserLeavePromptStore.getState().request).toBe(old);
  cancelOwnedLeaveConfirmation(old);
  await expect(original).resolves.toBe(false);
  const pending = requestLeaveConfirmation(other);
  cancelOwnedLeaveConfirmation(old);
  expect(useBrowserLeavePromptStore.getState().request).toBe(other);
  submitBrowserLeaveDecision(true);
  await expect(pending).resolves.toBe(true);
});
it("an overlapping operation is refused without stealing the incumbent's response", async () => {
  const first = request(), next = request();
  const original = requestLeaveConfirmation(first);
  await expect(requestLeaveConfirmation(next)).resolves.toBe(false);
  expect(useBrowserLeavePromptStore.getState().request).toBe(first);
  submitBrowserLeaveDecision(false);
  await expect(original).resolves.toBe(false);
});
