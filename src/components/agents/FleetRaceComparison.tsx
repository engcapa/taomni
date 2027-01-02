import { useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { artifactStatus } from "../../lib/orchestration/raceArtifact";
import { compareArtifact, type RaceChanges } from "../../lib/orchestration/raceComparison";
import { historyForSnapshot, type RaceWinner } from "../../lib/orchestration/raceHistory";
import { useOrchestrationStore as fleet, type OrchestrationUiState as State } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { useObservedOwner } from "./useObservedOwner";

type Props = {
  taskId: string;
  runId: string;
  record: RaceWinner;
  principal: (state: State, taskId: string) => string | null;
};

type Notice = { binding: string; result: "pending" | "failed" | RaceChanges };

export function FleetRaceComparison({ taskId, runId, record, principal }: Props) {
  const t = useT();
  const help = useId();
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
    return JSON.stringify([owner, index.subscriptionId, index.watermark, winner.revision, current]);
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
  useLayoutEffect(() => {
    if (!result || result === "pending") return;
    const button = restore.current;
    restore.current = null;
    if (button?.isConnected && document.activeElement === document.body) button.focus({ preventScroll: true });
  }, [result]);

  if (!owner.binding) return null;
  async function inspect(button: HTMLButtonElement) {
    const { binding } = owner;
    const state = fleet.getState();
    const winner = state.tasks.find((row) => row.id === winnerTaskId);
    if (active.current !== undefined || !binding || !winner || !owner.current() || !state.generation || !state.subscriptionId) return;
    const finish = (answer: RaceChanges | "failed") => {
      if (active.current !== timer || !owner.current()) return;
      window.clearTimeout(timer);
      active.current = undefined;
      setNotice({ binding, result: answer });
    };
    const timer = window.setTimeout(() => finish("failed"), 15000);
    restore.current = document.activeElement === button ? button : null;
    active.current = timer;
    setNotice({ binding, result: "pending" });
    try {
      finish(await compareArtifact(state.generation, runId, {
        subscriptionId: state.subscriptionId, raceId, taskId: winnerTaskId, dispatchId, eventSeq, revision: winner.revision,
      }));
    } catch {
      finish("failed");
    }
  }
  return <div className="mt-1 space-y-1">
    <p id={help} className="text-[var(--taomni-text-muted)]">{t("orchestration.raceCompareHelp")}</p>
    <Button data-testid="fleet-race-compare" aria-describedby={help}
      busy={result === "pending"} onClick={(event) => void inspect(event.currentTarget)}>
      {t("orchestration.raceCompare")}
    </Button>
    {result && <p data-testid="fleet-race-changes" role={result === "failed" ? "alert" : "status"}>
      {result === "pending" ? t("orchestration.raceComparing") : result === "failed" ? t("orchestration.raceCompareFailed")
        : t("orchestration.raceChanges", { ...result })}
    </p>}
  </div>;
}
