import { openFleetFeed } from "../../lib/orchestration/ipc";

/** @deprecated Legacy entry point kept as thin alias to `openFleetFeed` (§9.1). */
export function showAgentsComingSoon() {
  openFleetFeed();
}
