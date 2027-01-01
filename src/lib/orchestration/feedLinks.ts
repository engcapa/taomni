import type { OrchestrationRun, OrchestrationSubscriptionSnapshot, OrchestrationTask } from "./ipc";

export interface FeedLinks {
  worktrees: string[];
  pullRequests: string[];
  moreWorktrees: boolean;
  morePullRequests: boolean;
}

export interface LinkFilter { worktree: string; pullRequest: string }
export const noLinks: LinkFilter = { worktree: "", pullRequest: "" };
type Origin = { key: string; links: FeedLinks };
export interface FeedRegistry {
  subscriptionId: string;
  generation: string;
  byTask: Map<string, Origin>;
  worktrees: Map<string, string>;
  pullRequests: Map<string, string>;
  moreWorktrees: boolean;
  morePullRequests: boolean;
}

function registeredPR(id: string) {
  const parts = /^([A-Za-z0-9._-]{1,128})\/([A-Za-z0-9._-]{1,128})#[1-9][0-9]{0,9}$/.exec(id);
  return !!parts && parts.slice(1).every((s) => s !== "." && s !== ".." &&
    !/(?:gh[pousr]_|github_pat_|glpat-|xoxb-|^sk-.{16})/i.test(s));
}

function list(values: unknown, more: unknown, valid: (s: string) => boolean): values is string[] {
  if (!Array.isArray(values) || values.length > 16 || typeof more !== "boolean" ||
    (more && values.length !== 16) || new Set(values).size !== values.length) return false;
  for (const value of values) if (typeof value !== "string" || !valid(value)) return false;
  return true;
}

export function parseFeedLinks(raw: unknown): FeedLinks | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw) ||
    Object.keys(raw).length !== 4 || !["worktrees", "pullRequests", "moreWorktrees", "morePullRequests"]
      .every((key) => Object.hasOwn(raw, key))) return null;
  const { worktrees, pullRequests, moreWorktrees, morePullRequests } = raw as FeedLinks;
  if (!list(worktrees, moreWorktrees, (id) => /^wt-disp-[a-f0-9]{32}$/.test(id)) ||
    !list(pullRequests, morePullRequests, registeredPR) || (!worktrees.length && !pullRequests.length)) return null;
  return { worktrees: [...worktrees], pullRequests: [...pullRequests], moreWorktrees, morePullRequests };
}

// Keep references out of the general task projection, including on old,
// detached, locked and malformed subscriptions.
export function withoutFeedLinks(task: OrchestrationTask): OrchestrationTask {
  if (!Object.hasOwn(task, "feedLinks")) return task;
  const { feedLinks, ...publicTask } = task;
  return publicTask;
}

function identities<T extends { id: string }>(rows: T[]) {
  const byId = new Map<string, T | null>();
  for (const row of rows) byId.set(row.id, byId.has(row.id) ? null : row);
  return byId;
}

function originKey(task: OrchestrationTask, run: OrchestrationRun) {
  return JSON.stringify([task.runId, run.createdAtMs, run.projectId, task.id, task.createdAtMs]);
}

function index(subscriptionId: string, generation: string, byTask: Map<string, Origin>): FeedRegistry | null {
  if (!byTask.size) return null;
  const worktrees = new Map<string, string>();
  const pullRequests = new Map<string, string>();
  let moreWorktrees = false;
  let morePullRequests = false;
  function add(items: Map<string, string>, value: string, owner: string) {
    items.set(value, items.has(value) ? "" : owner);
  }
  for (const { key, links } of byTask.values()) {
    moreWorktrees ||= links.moreWorktrees;
    morePullRequests ||= links.morePullRequests;
    for (const id of links.worktrees) add(worktrees, id, key);
    for (const id of links.pullRequests) add(pullRequests, id, key);
  }
  // Both worktree IDs and PR watch keys are primary keys. A conflict
  // cannot be repaired just because one row disappears locally.
  let ambiguous = false;
  for (const values of [worktrees, pullRequests]) {
    for (const [id, key] of values) if (!key) {
      values.delete(id);
      ambiguous = true;
    }
  }
  if (ambiguous) for (const { links } of byTask.values()) {
    links.worktrees = links.worktrees.filter((id) => worktrees.has(id));
    links.pullRequests = links.pullRequests.filter((id) => pullRequests.has(id));
  }
  if (!worktrees.size && !pullRequests.size) return null;
  return { subscriptionId, generation, byTask, worktrees, pullRequests, moreWorktrees, morePullRequests };
}

export function feedRegistry(snap: OrchestrationSubscriptionSnapshot) {
  if (snap.windowLabel !== "main" || typeof snap.subscriptionId !== "string" ||
    !/^sub-[a-f0-9]{32}$/.test(snap.subscriptionId) || typeof snap.generation !== "string" || !snap.generation ||
    !Array.isArray(snap.capabilities) || snap.capabilities.filter((c) => c === "feed.links").length !== 1) return null;
  const runs = identities(snap.runs);
  const byTask = new Map<string, Origin>();
  for (const task of identities(snap.tasks).values()) {
    if (!task?.id || !task.runId) continue;
    const run = runs.get(task.runId);
    const links = parseFeedLinks(task.feedLinks);
    if (!run || (run.state !== "active" && run.state !== "settled") || !links ||
      (task.parentTaskId != null && links.pullRequests.length) ||
      !Number.isSafeInteger(task.createdAtMs) || !Number.isSafeInteger(run.createdAtMs)) continue;
    byTask.set(task.id, { key: originKey(task, run), links });
  }
  return index(snap.subscriptionId, snap.generation, byTask);
}

// Local changes can remove a row before the next authoritative snapshot.
// They may retire an association but can never create one.
export function keepFeedLinks(registry: FeedRegistry, tasks: OrchestrationTask[], runs: OrchestrationRun[]) {
  const sources = identities(tasks);
  const owners = identities(runs);
  const current = new Map<string, Origin>();
  for (const [id, row] of registry.byTask) {
    const task = sources.get(id);
    const run = task && owners.get(task.runId);
    if (task && run && (run.state === "active" || run.state === "settled") &&
      (task.parentTaskId == null || !row.links.pullRequests.length) && originKey(task, run) === row.key) current.set(id, row);
  }
  return current.size === registry.byTask.size ? registry :
    index(registry.subscriptionId, registry.generation, current);
}

export function retainedLinks(selection: LinkFilter, before: FeedRegistry | null, after: FeedRegistry | null): LinkFilter {
  if (!before || !after || before.generation !== after.generation) return noLinks;
  function retained(field: "worktrees" | "pullRequests", id: string) {
    const next = after?.[field].get(id);
    const prior = before?.[field].get(id);
    return id && prior && next === prior ? id : "";
  }
  return { worktree: retained("worktrees", selection.worktree), pullRequest: retained("pullRequests", selection.pullRequest) };
}

export function linkMatch(registry: FeedRegistry | null, selected: LinkFilter, taskId: string) {
  if (!selected.worktree && !selected.pullRequest) return true;
  if (!registry) return false;
  const row = registry.byTask.get(taskId);
  return !!row && (!selected.worktree || registry.worktrees.get(selected.worktree) === row.key) &&
    (!selected.pullRequest || registry.pullRequests.get(selected.pullRequest) === row.key);
}
