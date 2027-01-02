import { useLayoutEffect, useMemo, useRef } from "react";
import { acpDocumentOwner } from "../../stores/acpPlanApproval";
import { useObservedOwner } from "./useObservedOwner";

export function useAcpDocumentOwner(taskId: string | undefined) {
  return useObservedOwner(taskId, acpDocumentOwner);
}

// Keep a local approval usable only while that exact set of checkmarks is
// displayed. The callback handed to the submitter retains no file contents.
export function useDocumentConsent(review: object | undefined, current: () => boolean) {
  const marker = useMemo(() => Symbol(), [review]);
  const shown = useRef<symbol | undefined>(undefined);
  useLayoutEffect(() => {
    shown.current = marker;
    return () => { shown.current = undefined; };
  }, [marker]);
  return {
    current: () => shown.current === marker && current(),
    revoke: () => { if (shown.current === marker) shown.current = undefined; },
  };
}
