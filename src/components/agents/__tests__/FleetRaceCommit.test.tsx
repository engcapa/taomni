import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { confirmAppDialog } from "../../../lib/appDialogs";
import { getLocale, setLocale } from "../../../lib/i18n";
import {
  checkWinnerBranchResult, checkWinnerCommit, confirmWinnerRecovery, reviewWinnerCommit, reviewWinnerRecovery, saveWinnerCommit,
  type CommitBranchResult, type CommitResult,
} from "../../../lib/orchestration/raceCommit";
import { FleetRaceCandidate } from "../FleetRaceCandidate";
import { FleetRaceFiles } from "../FleetRaceFiles";

vi.mock("../../../lib/appDialogs", () => ({ confirmAppDialog: vi.fn() }));
vi.mock("../../../lib/orchestration/raceCommit", () => ({
  checkWinnerBranchResult: vi.fn(), checkWinnerCommit: vi.fn(), confirmWinnerRecovery: vi.fn(), reviewWinnerCommit: vi.fn(),
  reviewWinnerRecovery: vi.fn(), saveWinnerCommit: vi.fn(),
}));
const lang = getLocale();
const review = vi.mocked(reviewWinnerCommit);
const save = vi.mocked(saveWinnerCommit);
const read = vi.mocked(checkWinnerCommit);
const readBranch = vi.mocked(checkWinnerBranchResult);
const reviewRecovery = vi.mocked(reviewWinnerRecovery);
const recover = vi.mocked(confirmWinnerRecovery);
const confirm = vi.mocked(confirmAppDialog);
const winner = { generation: "g", runId: "run", taskId: "t", dispatchId: "d", raceId: "r", eventSeq: "9" };
const target = { subscriptionId: "sub-" + "1".repeat(32), raceId: "r", taskId: "t", dispatchId: "d", revision: "3", eventSeq: "9" };
const scope = { generation: "g", runId: "run", target, againstRunBase: "main" };
const candidate = {
  reference: "refs/taomni/candidates/t/d", parent: "a".repeat(40), tree: "b".repeat(40),
  object: "d42750e5d8f4da0d204a5a199dc2b7da187f3743", timestamp: 1700000000,
  author: "Taomni review <candidate@taomni.invalid>", subject: "Review saved race winner",
};
const saved: CommitResult = { candidate, status: "saved", branchUse: "free" };
const proof = () => ({
  scope, candidate, branchUse: "unknown" as const, review: "99b8b630-f71b-4705-83d9-d7b7910f7d2c",
  expiresAtMs: Date.now() + 5_000,
});
const recoveryProof = () => {
  const { review, ...rest } = proof();
  return { ...rest, recoveryReview: review };
};
const get = (id: string) => screen.getByTestId("fleet-race-" + id);
const absent = (id: string) => expect(screen.queryByTestId("fleet-race-" + id)).toBeNull();
const click = (id: string) => act(async () => { fireEvent.click(get(id)); });

function defer<T>() {
  let done!: (value: T) => void;
  const promise = new Promise<T>((resolve) => { done = resolve; });
  return { promise, done };
}

async function open(allowed = true, branchAllowed = false) {
  const registration = { ...winner, status: "complete" as const };
  const commit = allowed ? { registration, scope: () => scope, branchScope: branchAllowed ? () => scope : undefined } : undefined;
  render(<FleetRaceFiles current={() => true} inspect={async () => [{ path: "doc", before: "a", after: "b" }]}
    preview={async () => candidate} commit={commit} />);
  await click("files-toggle");
  await click("draft-check");
}

beforeEach(() => {
  setLocale("en");
  vi.useFakeTimers();
  review.mockReset().mockImplementation(async () => proof());
  confirm.mockReset().mockResolvedValue(true);
  save.mockReset().mockResolvedValue(saved);
  read.mockReset().mockResolvedValue(saved);
  readBranch.mockReset().mockResolvedValue({ ...saved, status: "branchMatchesSaved" });
  reviewRecovery.mockReset().mockImplementation(async () => recoveryProof());
  recover.mockReset().mockResolvedValue({ ...saved, status: "recoveryClosed" });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  setLocale(lang);
});

it("keeps the plain preview for older hosts without offering a write or a check", async () => {
  await open(false);
  expect(get("draft")).toHaveTextContent("No commit or reference was written.");
  absent("commit-save");
  absent("commit-check");
  expect(review).not.toHaveBeenCalled();
  expect(read).not.toHaveBeenCalled();
});

it("limits an unconfirmed save to a read, ignores a late acknowledgement and never repeats a known save", async () => {
  const pending = defer<CommitResult>();
  save.mockReturnValueOnce(pending.promise);
  await open();
  const button = get("commit-save");
  await act(async () => { fireEvent.click(button); fireEvent.click(button); });
  expect(review).toHaveBeenCalledOnce();
  expect(save).toHaveBeenCalledOnce();
  expect(get("commit-check")).toBeDisabled();
  act(() => vi.advanceTimersByTime(15_000));
  expect(get("commit-result")).toHaveTextContent("Save result unconfirmed.");
  absent("draft");
  absent("draft-check");
  read.mockRejectedValueOnce(new Error("/private/failure"));
  await click("commit-check");
  expect(get("commit-result")).toHaveTextContent("Check the save result again.");
  expect(document.body).not.toHaveTextContent("/private");
  await act(async () => pending.done(saved));
  expect(get("commit-result")).toHaveTextContent("Check the save result again.");
  await click("commit-check");
  expect(read).toHaveBeenLastCalledWith(scope, candidate);
  expect(get("commit-result")).toHaveTextContent("Candidate commit saved");
  read.mockResolvedValueOnce({ ...saved, status: "absent" });
  await click("commit-check");
  expect(get("commit-result")).toHaveTextContent("Check the save result again.");
  absent("draft-check");
  expect(save).toHaveBeenCalledOnce();
});

it("requires an explicit absent result and a fresh preview before retrying a rejected save", async () => {
  save.mockRejectedValueOnce(new Error("/private/ref"));
  await open();
  await click("commit-save");
  expect(get("commit-result")).toHaveTextContent("Save result unconfirmed.");
  expect(document.body).not.toHaveTextContent("/private/ref");
  absent("commit-save");
  absent("draft-check");
  read.mockResolvedValueOnce({ ...saved, status: "absent" });
  await click("commit-check");
  absent("commit-save");
  expect(get("draft-check")).toBeEnabled();
  await click("draft-check");
  await click("commit-save");
  expect(review).toHaveBeenCalledTimes(2);
  expect(confirm).toHaveBeenCalledTimes(2);
  expect(save).toHaveBeenCalledTimes(2);
});

it.each(["expiry", "pagehide", "file view", "second view"])("withdraws the owner's confirmation on %s", async (reason) => {
  const answer = defer<boolean>();
  confirm.mockReturnValueOnce(answer.promise);
  await open();
  if (reason === "file view") act(() => vi.advanceTimersByTime(59_999));
  await click("commit-save");
  const signal = confirm.mock.calls[0][0].signal;
  expect(signal?.aborted).toBe(false);
  if (reason === "expiry") act(() => vi.advanceTimersByTime(5_000));
  if (reason === "file view") act(() => vi.advanceTimersByTime(1));
  if (reason === "pagehide") fireEvent(window, new Event("pagehide"));
  if (reason === "second view") {
    await click("files-toggle");
    await click("files-toggle");
  }
  expect(signal?.aborted).toBe(true);
  await act(async () => answer.done(true));
  expect(save).not.toHaveBeenCalled();
  absent("draft");
  absent("commit-save");
  if (reason === "expiry") expect(get("commit-result")).toHaveTextContent("confirmation expired");
  else absent("commit-result");
});

it("rechecks wall time at the click even when the expiration callback has not run yet", async () => {
  const answer = defer<boolean>();
  confirm.mockReturnValueOnce(answer.promise);
  await open();
  await click("commit-save");
  vi.setSystemTime(Date.now() + 5_000);
  await act(async () => answer.done(true));
  expect(save).not.toHaveBeenCalled();
  expect(get("commit-result")).toHaveTextContent("confirmation expired");
});

it("does not let an old read clear a later save or display after the file view was closed", async () => {
  const pending = defer<CommitResult>();
  read.mockReturnValueOnce(pending.promise);
  await open();
  await click("commit-check");
  absent("draft");
  absent("commit-save");
  await click("files-toggle");
  await click("files-toggle");
  await click("draft-check");
  await click("commit-save");
  await act(async () => pending.done({ ...saved, status: "absent" }));
  expect(get("commit-result")).toHaveTextContent("Candidate commit saved");
  absent("draft-check");
  expect(save).toHaveBeenCalledOnce();
});

async function checkInterrupted() {
  read.mockResolvedValueOnce({ ...saved, status: "recoveryAvailable" });
  await click("commit-check");
  expect(get("commit-result")).toHaveTextContent("An interrupted save left a pending record.");
  absent("draft-check");
  absent("commit-save");
}

it("clears a verified interrupted record only after its own approval and never repurposes that approval to save", async () => {
  confirm.mockResolvedValueOnce(false);
  await open();
  absent("commit-recover");
  await checkInterrupted();
  get("commit-recover").focus();
  await click("commit-recover");
  expect(confirm).toHaveBeenLastCalledWith(expect.objectContaining({
    danger: true, title: "Clear the interrupted save record?", confirmLabel: "Clear pending save record",
    message: expect.stringContaining("does not write a Git reference, move the branch or retry saving"),
  }));
  expect(reviewRecovery).toHaveBeenCalledExactlyOnceWith(scope, candidate);
  expect(recover).not.toHaveBeenCalled();
  expect(save).not.toHaveBeenCalled();
  expect(get("commit-recover")).toHaveFocus();

  const button = get("commit-recover");
  await act(async () => { fireEvent.click(button); fireEvent.click(button); });
  expect(reviewRecovery).toHaveBeenCalledTimes(2);
  expect(recover).toHaveBeenCalledExactlyOnceWith(scope, expect.objectContaining({ candidate }));
  expect(get("commit-result")).toHaveTextContent("Pending save record closed. The private reference was absent when checked.");
  expect(get("commit-check")).toHaveFocus();
  absent("commit-recover");
  absent("commit-save");
  expect(save).not.toHaveBeenCalled();

  await click("draft-check");
  await click("commit-save");
  expect(review).toHaveBeenCalledExactlyOnceWith(scope, candidate);
  expect(save).toHaveBeenCalledOnce();
});

it("rejects a late recovery acknowledgement and requires a fresh result check before any retry", async () => {
  const pending = defer<CommitResult>();
  recover.mockReturnValueOnce(pending.promise);
  await open();
  await checkInterrupted();
  await click("commit-recover");
  expect(get("commit-check")).toBeDisabled();
  act(() => vi.advanceTimersByTime(15_000));
  expect(get("commit-result")).toHaveTextContent("Could not confirm that the pending record was cleared.");
  absent("commit-recover");
  absent("commit-save");
  absent("draft-check");
  await act(async () => pending.done({ ...saved, status: "recoveryClosed" }));
  expect(get("commit-result")).toHaveTextContent("Check the save result again.");
  await checkInterrupted();
  expect(get("commit-recover")).toBeEnabled();
  expect(recover).toHaveBeenCalledOnce();
  expect(save).not.toHaveBeenCalled();
});

it("revokes pending recovery confirmation on pagehide without issuing a write", async () => {
  const answer = defer<boolean>();
  confirm.mockReturnValueOnce(answer.promise);
  await open();
  await checkInterrupted();
  await click("commit-recover");
  const signal = confirm.mock.calls[0][0].signal;
  expect(signal?.aborted).toBe(false);
  fireEvent(window, new Event("pagehide"));
  expect(signal?.aborted).toBe(true);
  await act(async () => answer.done(true));
  expect(recover).not.toHaveBeenCalled();
  expect(save).not.toHaveBeenCalled();
  absent("commit-result");
});

it("keeps the moved-branch panel strictly read-only, even for a recoverable reply", async () => {
  const registration = { ...winner, status: "complete" as const };
  render(<FleetRaceCandidate current={() => true} commit={{ registration, scope: () => scope }} />);
  await checkInterrupted();
  absent("commit-recover");
  expect(reviewRecovery).not.toHaveBeenCalled();
  expect(recover).not.toHaveBeenCalled();
});

it("reads present absence after a lost acknowledgement and actual closure without asserting what happened earlier", async () => {
  const pending = defer<CommitResult>();
  recover.mockReturnValueOnce(pending.promise);
  await open();
  await checkInterrupted();
  await click("commit-recover");
  expect(recover).toHaveBeenCalledOnce();
  act(() => vi.advanceTimersByTime(15_000));
  expect(get("commit-result")).toHaveTextContent("Could not confirm that the pending record was cleared.");

  await click("files-toggle");
  await click("files-toggle");
  absent("commit-save");
  absent("commit-recover");
  read.mockResolvedValueOnce({ ...saved, status: "absent" });
  await click("commit-check");
  expect(get("commit-result")).toHaveTextContent("No private reference was found now. What happened during the earlier attempt is unknown.");
  await act(async () => pending.done({ ...saved, status: "recoveryClosed" }));
  expect(get("commit-result")).not.toHaveTextContent("Pending save record closed.");
  absent("commit-save");
  absent("commit-recover");
  expect(get("draft-check")).toBeEnabled();
  expect(save).not.toHaveBeenCalled();
  expect(recover).toHaveBeenCalledOnce();
});

it("qualifies an ordinary absent readback after a page restart as an observation, not historical evidence", async () => {
  const registration = { ...winner, status: "complete" as const };
  render(<FleetRaceCandidate current={() => true} commit={{ registration, scope: () => scope }} />);
  read.mockResolvedValueOnce({ ...saved, status: "absent" });
  await click("commit-check");
  expect(get("commit-result").parentElement).toHaveTextContent("This does not establish whether it existed earlier.");
  expect(save).not.toHaveBeenCalled();
  expect(recover).not.toHaveBeenCalled();
});

it("opens branch readback only after an independently checked saved candidate and never repeats a write", async () => {
  await open(true, true);
  absent("branch-result-check");
  await click("commit-save");
  expect(save).toHaveBeenCalledOnce();
  absent("branch-result-check");
  await click("commit-check");
  absent("branch-result");
  expect(readBranch).not.toHaveBeenCalled();
  const button = get("branch-result-check");
  button.focus();
  await act(async () => { fireEvent.click(button); fireEvent.click(button); });
  expect(readBranch).toHaveBeenCalledExactlyOnceWith(scope, candidate);
  expect(get("branch-result")).toHaveTextContent("The base branch currently points to the verified private commit.");
  expect(button).toHaveFocus();
  expect(save).toHaveBeenCalledOnce();
  expect(recover).not.toHaveBeenCalled();
  absent("commit-save");
  await click("commit-check");
  absent("branch-result");
  expect(readBranch).toHaveBeenCalledOnce();
});

it("does not offer branch readback to an older host even after checking its private save", async () => {
  await open();
  await click("commit-check");
  expect(get("commit-result")).toHaveTextContent("Candidate commit saved");
  absent("branch-result-check");
  expect(readBranch).not.toHaveBeenCalled();
});

it("drops a late branch observation when the source view closes or a later private check replaces it", async () => {
  await open(true, true);
  await click("commit-check");
  const pending = defer<CommitBranchResult>();
  readBranch.mockReturnValueOnce(pending.promise);
  await click("branch-result-check");
  expect(get("branch-result-check")).toHaveAttribute("aria-busy", "true");
  await click("files-toggle");
  absent("branch-result-check");
  await act(async () => pending.done({ ...saved, status: "branchElsewhere" }));
  absent("branch-result");
  await click("files-toggle");
  absent("branch-result-check");
  await click("commit-check");
  readBranch.mockRejectedValueOnce(new Error("private path error"));
  await click("branch-result-check");
  expect(get("branch-result")).toHaveTextContent("Could not verify the current base branch tip.");
  expect(get("branch-result")).not.toHaveTextContent("private path");
  expect(save).not.toHaveBeenCalled();
  expect(recover).not.toHaveBeenCalled();
});

it("does not restore a late branch result after the dedicated capability is withdrawn", async () => {
  const registration = { ...winner, status: "complete" as const };
  const commit = { registration, scope: () => scope, branchScope: () => scope };
  const view = render(<FleetRaceCandidate current={() => true} commit={commit} />);
  await click("commit-check");
  const pending = defer<CommitBranchResult>();
  readBranch.mockReturnValueOnce(pending.promise);
  await click("branch-result-check");
  view.rerender(<FleetRaceCandidate current={() => true} commit={{ registration, scope: commit.scope }} />);
  absent("branch-result-check");
  await act(async () => pending.done({ ...saved, status: "branchMatchesSaved" }));
  absent("branch-result");
  expect(save).not.toHaveBeenCalled();
  expect(recover).not.toHaveBeenCalled();
});
