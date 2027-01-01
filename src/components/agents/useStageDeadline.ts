import { useEffect, useState } from "react";
import { stageTimeValid } from "../../lib/orchestration/stageWindow";
import { useDeadline } from "./FleetApproval";

// A timeout follows elapsed time. Check the wall clock too while the user
// is reading and on return from a suspended or background WebView.
export function useStageDeadline(scope?: { expiresAtMs: number }) {
  const expired = useDeadline(scope?.expiresAtMs);
  const [withdrawn, setWithdrawn] = useState<WeakSet<object>>(() => new WeakSet());
  const revoked = !!scope && (expired || withdrawn.has(scope) || !stageTimeValid(scope));
  useEffect(() => {
    if (!scope || revoked) return;
    const check = () => {
      if (!stageTimeValid(scope)) setWithdrawn(new WeakSet([scope]));
    };
    const timer = window.setInterval(check, 1000);
    window.addEventListener("focus", check);
    window.addEventListener("pageshow", check);
    document.addEventListener("visibilitychange", check);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", check);
      window.removeEventListener("pageshow", check);
      document.removeEventListener("visibilitychange", check);
    };
  }, [scope, revoked]);
  return revoked;
}
