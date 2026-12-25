import type { OrchestrationTask } from "../../lib/orchestration/ipc";

export function usageTokens(usage: NonNullable<OrchestrationTask["usage"]>) {
  return usage.input + usage.cached + usage.cacheWrite + usage.output;
}

/** Use calendar days, including a short or long day during a DST transition.
 * A multi-day task without dated measurements has no defensible daily bucket. */
export function observedWeek(tasks: OrchestrationTask[], today = new Date()) {
  const days = Array.from({ length: 7 }, (_, index) => {
    const date = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 6 + index);
    return { date, count: null as number | null };
  });
  for (const { usage } of tasks) {
    if (usage?.observedAtMs == null) continue;
    const date = new Date(usage.observedAtMs);
    const midnight = date.setHours(0, 0, 0, 0);
    const day = days.find((item) => item.date.getTime() === midnight);
    if (day) day.count = (day.count ?? 0) + usageTokens(usage);
  }
  return days;
}
