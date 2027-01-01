import type { OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";

// Browser-only sample keys. No repository path, checkout or online status.
export function subscribeFeedLinks(snapshot: OrchestrationSubscriptionSnapshot) {
  snapshot.subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
  snapshot.windowLabel = "main";
  snapshot.capabilities = [...(snapshot.capabilities ?? []), "feed.links"];
  const extra = new URLSearchParams(location.search).get("feedLinks");
  if (extra === "ranges") {
    snapshot.tasks.push({ ...snapshot.tasks.find((task) => task.id === "T-147")!, id: "T-extra" });
    snapshot.tasks.forEach((task, i) => {
      const ids = Array.from({ length: 16 }, (_, n) => String(i * 16 + n).padStart(3, "0"));
      task.feedLinks = {
        worktrees: ids.map((id) => "wt-disp-" + id.padStart(32, "0")),
        pullRequests: ids.map((id) => "Demo/Project" + id + "#1"),
        morePullRequests: false, moreWorktrees: false,
      };
    });
    return;
  }
  const tree = (digit: string) => "wt-disp-" + digit.repeat(32);
  for (const task of snapshot.tasks) {
    const base = { worktrees: [] as string[], pullRequests: [] as string[], moreWorktrees: false, morePullRequests: false };
    if (task.id === "T-141") task.feedLinks = { ...base, worktrees: [tree("a")], pullRequests: ["Demo/Billing#71"] };
    if (task.id === "T-142") task.feedLinks = { ...base, worktrees: [tree("b")], pullRequests: ["Demo/billing#71"] };
    if (task.id === "T-143") task.feedLinks = { ...base, worktrees: [tree("c")] };
    if (task.id === "T-147") task.feedLinks = { ...base, pullRequests: ["Demo/Checkout#4"] };
    if (extra === "limits" && task.id === "T-146") task.feedLinks = {
      worktrees: Array.from({ length: 16 }, (_, i) => "wt-disp-" + String(i).padStart(32, "0")),
      pullRequests: Array.from({ length: 16 }, (_, i) => "Demo/Review#" + (i + 1)),
      moreWorktrees: true, morePullRequests: true,
    };
  }
}
