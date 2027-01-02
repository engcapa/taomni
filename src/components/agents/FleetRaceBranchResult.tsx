import { useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  checkWinnerBranchResult, type CommitBranchResult, type CommitScope,
} from "../../lib/orchestration/raceCommit";
import type { RaceCandidate } from "../../lib/orchestration/raceCandidate";
import { Button } from "../ui/Button";

type Props = {
  scope: () => CommitScope;
  candidate: RaceCandidate;
  current: () => boolean;
};

export function FleetRaceBranchResult({ scope, candidate, current }: Props) {
  const t = useT();
  const help = useId();
  const [status, setStatus] = useState<CommitBranchResult["status"]>();
  const [busy, setBusy] = useState(false);
  const active = useRef<number | undefined>(undefined);
  const restore = useRef<HTMLButtonElement | null>(null);
  useLayoutEffect(() => () => {
    window.clearTimeout(active.current);
    active.current = undefined;
    restore.current = null;
  }, []);
  useLayoutEffect(() => {
    if (busy) return;
    const button = restore.current;
    restore.current = null;
    if (button?.isConnected && document.activeElement === document.body) button.focus({ preventScroll: true });
  }, [busy]);

  async function observe(button: HTMLButtonElement) {
    if (!current() || document.hidden || active.current !== undefined) return;
    const finish = (reply: CommitBranchResult["status"]) => {
      if (active.current !== timeout || !current() || document.hidden) return;
      window.clearTimeout(timeout);
      active.current = undefined;
      setStatus(reply);
      setBusy(false);
    };
    const timeout = window.setTimeout(() => finish("uncertain"), 15_000);
    active.current = timeout;
    restore.current = document.activeElement === button ? button : null;
    setBusy(true);
    setStatus(undefined);
    try {
      finish((await checkWinnerBranchResult(scope(), candidate)).status);
    } catch {
      finish("uncertain");
    }
  }

  return <div className="min-w-0 space-y-1">
    <p id={help} className="text-[var(--taomni-text-muted)]">{t("orchestration.raceBranchResultHelp")}</p>
    <Button data-testid="fleet-race-branch-result-check" aria-describedby={help} busy={busy} disabled={busy}
      onClick={(event) => void observe(event.currentTarget)}>{t("orchestration.raceBranchResultCheck")}</Button>
    {status && <p role={status === "uncertain" ? "alert" : "status"} data-testid="fleet-race-branch-result">
      {t(status === "branchMatchesSaved" ? "orchestration.raceBranchResultMatches"
        : status === "branchAtOriginalBase" ? "orchestration.raceBranchResultOriginal"
        : status === "branchElsewhere" ? "orchestration.raceBranchResultElsewhere"
        : "orchestration.raceBranchResultUnknown")}
    </p>}
  </div>;
}
