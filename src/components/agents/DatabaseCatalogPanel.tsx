import { useLayoutEffect, useState } from "react";
import { CatalogReviewPanel } from "./CatalogControls";
import { useDeadline } from "./FleetApproval";

// A stalled poll cannot extend collection. Core may already have recorded
// consumption or revocation, so only a new receipt can name the outcome.
export function DatabaseCatalogPanel(props: Parameters<typeof CatalogReviewPanel>[0]) {
  const { view, notices } = props;
  const ready = view.live?.state === "ready" ? view.live : undefined;
  const elapsed = useDeadline(ready?.expiresAtMs);
  const [closed, setClosed] = useState<string>();
  useLayoutEffect(() => {
    if (elapsed && ready) setClosed(ready.operationId);
  }, [elapsed, ready]);
  if (ready && (elapsed || closed === ready.operationId)) {
    return <CatalogReviewPanel {...props}
      view={{ ...view, notice: "lost", history: undefined, live: undefined }}
      notices={{ ...notices, lost: "orchestration.dbCollectionEnded" }} />;
  }

  // History is task-wide. Do not advertise delivery to the current worker
  // for a ready row from another dispatch, even after reopening the task.
  const history = view.history?.filter((row) => row.state !== "ready" || row === ready);
  if (history && history.length !== view.history?.length) {
    return <CatalogReviewPanel {...props}
      view={{ ...view, history: history.length ? history : undefined, notice: view.notice ?? "lost" }}
      notices={{ ...notices, lost: "orchestration.dbPriorCollection" }} />;
  }
  return <CatalogReviewPanel {...props} />;
}
