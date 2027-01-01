import { expect, it } from "vitest";
import { createSeedState } from "../../stubs/commands/orchestrationSeed";
import { subscribeFeedLinks } from "../../stubs/commands/orchestrationFeedLinks";
import type { OrchestrationSubscriptionSnapshot } from "./ipc";
import { feedRegistry, keepFeedLinks, linkMatch, parseFeedLinks, retainedLinks, withoutFeedLinks } from "./feedLinks";

function sample() {
  const state = createSeedState();
  const snap: OrchestrationSubscriptionSnapshot = {
    ...state, subscriptionId: "", watermarkSeq: String(state.seq),
    settings: { maxConcurrentSlots: 3, activeSlots: 2 },
  };
  subscribeFeedLinks(snap);
  return snap;
}
const worktree = "wt-disp-" + "a".repeat(32);
const pullRequest = "Demo/Billing#71";
const record = { worktrees: [worktree], pullRequests: [pullRequest], moreWorktrees: false, morePullRequests: false };

it("accepts only exact bounded registration keys without a root, URL, credential or path", () => {
  expect(parseFeedLinks(record)).toEqual(record);
  for (const value of ["x", "./R#2", "o/..#1", "o/./r#2", "a/b#0", "a/b#01", "a/b#10000000000", "a/b#1\n",
    "https://github.com/Demo/Project#2", "user:pass@owner/project#2", "目录/repo#4", "a/b?token=s#1",
    "a/" + "b".repeat(129) + "#1", "sk-" + "z".repeat(16) + "/b#1", "a/sk-" + "z".repeat(16) + "#1",
    ...["ghp_", "GHO_", "ghu_", "ghs_", "ghr_", "GiTHub_PAT_", "GlpAt-", "xoxb-"].map((token) => "o/x" + token + "test#1"),
  ]) expect(parseFeedLinks({ ...record, pullRequests: [value] })).toBeNull();
  for (const id of ["a/b#1", "A.b-_/task-" + "b".repeat(32) + "#1", "a".repeat(128) + "/" + "b".repeat(128) + "#9999999999"]) {
    expect(parseFeedLinks({ ...record, pullRequests: [id] })?.pullRequests).toEqual([id]);
  }
  for (const id of [worktree.toUpperCase(), worktree.slice(1), worktree + "0", "/tmp/" + worktree, "wt-disp-abcdef", null]) {
    expect(parseFeedLinks({ ...record, worktrees: [id] })).toBeNull();
  }
});

it("requires finite arrays and explicit truncation flags, never additional identity fields", () => {
  const pr = Array.from({ length: 16 }, (_, i) => "O/R#" + (i + 1));
  const full = { ...record, pullRequests: pr, morePullRequests: true };
  expect(parseFeedLinks(full)).toEqual(full);
  for (const bad of [null, [], { ...record, root: "/private" }, { ...record, moreWorktrees: 1 },
    { ...record, morePullRequests: true }, { ...record, moreWorktrees: true }, { ...record, worktrees: worktree },
    { ...record, moreWorktrees: undefined }, { ...record, pullRequests: [pullRequest, pullRequest] },
    { ...full, pullRequests: [...pr, "O/R#17"] }, { ...record, worktrees: [worktree, worktree] },
  ]) expect(parseFeedLinks(bad)).toBeNull();
});

it("requires the original explicit window and capability, then keeps the general projection clean", () => {
  const snap = sample();
  expect(feedRegistry(snap)?.worktrees.size).toBe(3);
  expect(withoutFeedLinks(snap.tasks[0])).not.toHaveProperty("feedLinks");
  for (const bad of [
    { windowLabel: undefined }, { windowLabel: "detached" }, { subscriptionId: "legacy" },
    { generation: "" }, { capabilities: [] }, { capabilities: ["feed.links", "feed.links"] },
    { capabilities: ["feed.links.preview"] },
  ]) expect(feedRegistry({ ...snap, ...bad })).toBeNull();
  for (const state of ["frozen", "archived"] as const) {
    expect(feedRegistry({ ...snap, runs: snap.runs.map((run) => ({ ...run, state })) })).toBeNull();
  }
  expect(feedRegistry({ ...snap, runs: [...snap.runs, ...snap.runs] })).toBeNull();
  expect(feedRegistry({ ...snap, tasks: [...snap.tasks, ...snap.tasks] })).toBeNull();
});

it("matches PR spelling and worktree identity exactly and removes a reused link on source replacement", () => {
  const snap = sample();
  const index = feedRegistry(snap)!;
  const choice = { worktree, pullRequest };
  expect(linkMatch(index, choice, "T-141")).toBe(true);
  expect(linkMatch(index, { ...choice, pullRequest: pullRequest.toLowerCase() }, "T-141")).toBe(false);
  expect(linkMatch(index, { ...choice, worktree: worktree.slice(0, -1) }, "T-141")).toBe(false);
  expect(linkMatch(index, choice, "T-142")).toBe(false);
  const refreshed = feedRegistry({ ...snap, subscriptionId: "sub-" + "c".repeat(32) });
  expect(retainedLinks(choice, index, refreshed)).toEqual(choice);
  const changed = snap.tasks.map((task) => task.id === "T-141" ? { ...task, createdAtMs: task.createdAtMs + 1 } : task);
  expect(retainedLinks(choice, index, feedRegistry({ ...snap, tasks: changed }))).toEqual({ worktree: "", pullRequest: "" });
  expect(keepFeedLinks(index, changed, snap.runs)?.worktrees.has(worktree)).toBe(false);
  expect(keepFeedLinks(index, snap.tasks, snap.runs)).toBe(index);
  const runs = snap.runs.map((run) => ({ ...run, projectId: "other-project" }));
  expect(keepFeedLinks(index, snap.tasks, runs)).toBeNull();
  expect(retainedLinks(choice, index, feedRegistry({ ...snap, runs }))).toEqual({ worktree: "", pullRequest: "" });
  expect(retainedLinks(choice, index, feedRegistry({ ...snap, generation: "new-service" }))).toEqual({ worktree: "", pullRequest: "" });
});

it("rejects duplicate primary keys even when only one claimant later remains", () => {
  const snap = sample();
  snap.tasks[1].feedLinks = record;
  const conflict = feedRegistry(snap)!;
  expect(conflict.worktrees.has(worktree)).toBe(false);
  expect(conflict.pullRequests.has(pullRequest)).toBe(false);
  const next = keepFeedLinks(conflict, snap.tasks.filter((task) => task.id !== "T-142"), snap.runs)!;
  expect(next.worktrees.has(worktree)).toBe(false);
  expect(next.pullRequests.has(pullRequest)).toBe(false);
});
