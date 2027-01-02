import { useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { artifactStatus } from "../../lib/orchestration/raceArtifact";
import { compareArtifact, eligibleBranch, inspectRaceFiles, previewRaceCommit, reviewRaceBranch, type BranchReview, type RaceChanges } from "../../lib/orchestration/raceComparison";
import { historyForSnapshot, type RaceWinner } from "../../lib/orchestration/raceHistory";
import { useOrchestrationStore as fleet, type OrchestrationUiState as State } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { fitsFileReview } from "../../lib/orchestration/raceFiles";
import { FleetRaceCandidate } from "./FleetRaceCandidate";
import { FleetRaceFiles } from "./FleetRaceFiles";
import { useObservedOwner } from "./useObservedOwner";

type Props = {
  taskId: string;
  runId: string;
  record: RaceWinner;
  principal: (state: State, taskId: string) => string | null;
};

type Notice = {
  binding: string;
  result: "pending" | "failed" | RaceChanges;
  branch?: "pending" | "failed" | BranchReview;
};

function baseFor(state: State, runId: string) {
  const name = state.runs.find((run) => run.id === runId)?.baseRef;
  return name && state.capabilities.includes("race.reviewBranch") && eligibleBranch(name) ? name : null;
}

export function FleetRaceComparison({ taskId, runId, record, principal }: Props) {
  const t = useT();
  const help = useId();
  const branchHelp = useId();
  const { raceId, winnerTaskId, dispatchId, eventSeq } = record;
  const resolve = useCallback((state: State, id: string) => {
    const owner = principal(state, id);
    const index = state.raceArtifacts;
    if (!owner || state.loading || !state.capabilities.includes("race.compareArtifact")
      || !index || index.generation !== state.generation || index.subscriptionId !== state.subscriptionId
      || index.watermark !== state.watermarkSeq) return null;
    const current = historyForSnapshot(state.tasks, state.watermarkSeq).get(winnerTaskId);
    const winner = state.tasks.find((row) => row.runId === runId && row.id === winnerTaskId);
    if (!current || !winner || !/^[1-9]\d{0,18}$/.test(winner.revision) || current.raceId !== raceId
      || current.dispatchId !== dispatchId || current.eventSeq !== eventSeq
      || artifactStatus(index, current, runId) !== "complete") return null;
    return JSON.stringify([owner, index.subscriptionId, index.watermark, winner.revision, current, baseFor(state, runId), state.capabilities.includes("race.inspectFiles"), state.capabilities.includes("race.previewCommit"), state.capabilities.includes("race.saveCommit"), state.capabilities.includes("race.checkBranchResult")]);
  }, [principal, runId, winnerTaskId, raceId, dispatchId, eventSeq]);
  const owner = useObservedOwner(taskId, resolve);
  const [notice, setNotice] = useState<Notice>();
  const restore = useRef<HTMLButtonElement | null>(null);
  const active = useRef<number | undefined>(undefined);
  useLayoutEffect(() => {
    setNotice(undefined);
    return () => {
      restore.current = null;
      window.clearTimeout(active.current);
      active.current = undefined;
    };
  }, [owner.binding]);

  const result = notice && notice.binding === owner.binding ? notice.result : undefined;
  const branch = result && notice?.branch;
  const base = baseFor(fleet.getState(), runId);
  useLayoutEffect(() => {
    if (!result || result === "pending" || branch === "pending") return;
    const button = restore.current;
    restore.current = null;
    if (button?.isConnected && document.activeElement === document.body) button.focus({ preventScroll: true });
  }, [result, branch]);

  if (!owner.binding) return null;
  async function inspect(button: HTMLButtonElement, against?: string) {
    const { binding } = owner;
    const state = fleet.getState();
    const winner = state.tasks.find((row) => row.id === winnerTaskId);
    if (active.current !== undefined || !binding || !winner || !owner.current() || !state.generation || !state.subscriptionId) return;
    const prior = against && typeof result === "object" ? result : undefined;
    if (against && (!prior || baseFor(state, runId) !== against)) return;
    const finish = (reply?: Notice) => {
      if (active.current !== timer || !owner.current()) return;
      window.clearTimeout(timer);
      active.current = undefined;
      setNotice(reply ?? (prior ? { binding, result: prior, branch: "failed" } : { binding, result: "failed" }));
    };
    const timer = window.setTimeout(() => finish(), 15000);
    restore.current = document.activeElement === button ? button : null;
    active.current = timer;
    setNotice(prior ? { binding, result: prior, branch: "pending" } : { binding, result: "pending" });
    const target = {
      subscriptionId: state.subscriptionId, raceId, taskId: winnerTaskId, dispatchId, eventSeq, revision: winner.revision,
    };
    try {
      if (prior && against) {
        const review = await reviewRaceBranch(state.generation, runId, target, against, prior);
        finish({ binding, result: prior, branch: review });
      } else {
        finish({ binding, result: await compareArtifact(state.generation, runId, target) });
      }
    } catch {
      finish();
    }
  }
  function textTarget(against: string, prior: RaceChanges) {
    const state = fleet.getState();
    const winner = state.tasks.find((row) => row.id === winnerTaskId && row.runId === runId);
    if (!owner.current() || active.current !== undefined || !winner || !state.generation || !state.subscriptionId
      || !state.capabilities.includes("race.inspectFiles") || baseFor(state, runId) !== against) throw new Error("unverified");
    return [state.generation, runId, {
      subscriptionId: state.subscriptionId, raceId, taskId: winnerTaskId, dispatchId, eventSeq, revision: winner.revision,
    }, against, prior] as const;
  }
  const registration = fleet.getState().raceArtifacts?.winners.get(winnerTaskId);
  function commitTarget(against: string, prior: RaceChanges) {
    const state = fleet.getState();
    if (!registration || state.raceArtifacts?.winners.get(winnerTaskId) !== registration
      || !state.capabilities.includes("race.previewCommit") || !state.capabilities.includes("race.saveCommit")) {
      throw new Error("unverified");
    }
    const [generation, runId, target, againstRunBase] = textTarget(against, prior);
    return { generation, runId, target, againstRunBase };
  }
  const currentFiles = () => owner.current() && active.current === undefined
    && registration === fleet.getState().raceArtifacts?.winners.get(winnerTaskId);
  const commit = registration && base && typeof result === "object" && fleet.getState().capabilities.includes("race.inspectFiles")
    && fleet.getState().capabilities.includes("race.previewCommit") && fleet.getState().capabilities.includes("race.saveCommit")
    ? {
      registration, scope: () => commitTarget(base, result),
      branchScope: fleet.getState().capabilities.includes("race.checkBranchResult") ? () => {
        if (!fleet.getState().capabilities.includes("race.checkBranchResult")) throw new Error("unverified");
        return commitTarget(base, result);
      } : undefined,
    } : undefined;

  return <div className="mt-1 space-y-1">
    <p id={help} className="text-[var(--taomni-text-muted)]">{t("orchestration.raceCompareHelp")}</p>
    <Button data-testid="fleet-race-compare" aria-describedby={help}
      disabled={branch === "pending"} busy={result === "pending"} onClick={(event) => void inspect(event.currentTarget)}>
      {t("orchestration.raceCompare")}
    </Button>
    {result && <p data-testid="fleet-race-changes" role={result === "failed" ? "alert" : "status"}>
      {result === "pending" ? t("orchestration.raceComparing") : result === "failed" ? t("orchestration.raceCompareFailed")
        : t("orchestration.raceChanges", { ...result })}
    </p>}
    {typeof result === "object" && base && <>
      <p id={branchHelp} className="text-[var(--taomni-text-muted)]">{t("orchestration.raceBranchHelp")}</p>
      <Button data-testid="fleet-race-check-branch" aria-describedby={branchHelp} className="max-w-full whitespace-normal break-all"
        busy={branch === "pending"} onClick={(event) => void inspect(event.currentTarget, base)}>
        {t("orchestration.raceBranchButton", { name: base })}
      </Button>
      {branch && <p data-testid="fleet-race-branch-report" role={branch === "failed" ? "alert" : "status"}>
        {branch === "pending" ? t("orchestration.raceBranchChecking")
          : branch === "failed" ? t("orchestration.raceBranchFailed")
            : <>{t(branch.atBase ? "orchestration.raceBranchUnchanged" : "orchestration.raceBranchMoved")}{" "}
              {t("orchestration.raceBranchCounts", {
                branchPaths: branch.branchPaths,
                overlappingWinnerPaths: branch.overlappingWinnerPaths,
              })}</>}
      </p>}
      {typeof branch === "object" && !branch.atBase && commit
        && <FleetRaceCandidate key={owner.binding} current={currentFiles} commit={commit} />}
      {typeof branch === "object" && branch.atBase && fitsFileReview(result)
        && fleet.getState().capabilities.includes("race.inspectFiles")
        && <FleetRaceFiles key={owner.binding}
          current={currentFiles}
          inspect={async () => inspectRaceFiles(...textTarget(base, result))}
          commit={commit}
          preview={fleet.getState().capabilities.includes("race.previewCommit")
            ? async (files) => previewRaceCommit(...textTarget(base, result), files) : undefined} />}
    </>}
  </div>;
}
