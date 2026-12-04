import { useEffect, useState, type ReactNode } from "react";

/** Restored tabs start on first selection, then keep their editors and drafts mounted. */
export function OnFirstVisit({ active, children }: { active: boolean; children: ReactNode }) {
  const [visited, setVisited] = useState(active);
  useEffect(() => {
    if (active) setVisited(true);
  }, [active]);
  return active || visited ? children : null;
}
