import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { clearComparison, comparisonRun, sameRun } from "../../lib/orchestration/historyComparison";
import {
  approveSource, checkSources, previewSources, type SourceRequest, type SourceView,
} from "../../lib/orchestration/historySourceGroup";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

type Timer = ReturnType<typeof setTimeout>;
interface Flight {
  request: SourceRequest;
  spent: Set<string>;
  controller: AbortController;
  deciding?: boolean;
  expires?: Timer;
  poll?: Timer;
  watchdog?: Timer;
}
type Issue = "sourcesInvalid" | "sourcesChanged" | "sourcesUnavailable" | "sourcesLost";
type Phase = "preview" | "consent" | "approve";

function current(f: Flight, epoch: number) {
  const owner = fleet.getState();
  const security = vault.getState();
  const { selection, caller } = f.request;
  return !f.controller.signal.aborted && owner.windowLabel === "main" && owner.connected
    && owner.generation === caller.generation && owner.subscriptionId === caller.subscriptionId
    && owner.capabilities.includes("history.sources") && owner.capabilities.includes("run.tools")
    && security.securityEpoch === epoch && security.state !== "locked"
    && !security.requiresUnlock && !security.transitionPending
    && selection.entries.every(({ run }) => {
      const matches = owner.runs.filter((r) => r.id === run.runId);
      return matches.length === 1 && matches[0].projectId === selection.projectId
        && sameRun(comparisonRun(matches[0]), run);
    });
}

function withdraw(f: Flight) {
  f.controller.abort();
  clearTimeout(f.expires);
  clearTimeout(f.poll);
  clearTimeout(f.watchdog);
  // No retries after uncertain delivery, including during unmount.
  void clearComparison(f.request.caller).catch(() => undefined);
}

export function useHistorySourceReview(epoch: number, resetSelection: () => void) {
  const t = useT();
  const [view, setView] = useState<SourceView>();
  const [phase, setPhase] = useState<Phase>();
  const [issue, setIssue] = useState<Issue>();
  const flight = useRef<Flight | null>(null);
  const discard = useCallback((error?: Issue) => {
    const previous = flight.current;
    flight.current = null;
    if (previous) withdraw(previous);
    setView(undefined);
    setPhase(undefined);
    setIssue(error);
  }, []);

  useLayoutEffect(() => {
    function observe() {
      if (flight.current && !current(flight.current, epoch)) {
        discard("sourcesChanged");
        resetSelection();
      }
    }
    const releaseFleet = fleet.subscribe(observe);
    const releaseVault = vault.subscribe(observe);
    return () => {
      releaseVault();
      releaseFleet();
      if (flight.current) withdraw(flight.current);
      flight.current = null;
    };
  }, [epoch, discard, resetSelection]);

  const live = (f: Flight) => flight.current === f && current(f, epoch);

  async function preview(request: SourceRequest) {
    if (flight.current || phase) return;
    const f: Flight = { request, spent: new Set(), controller: new AbortController() };
    if (!current(f, epoch)) return;
    flight.current = f;
    setIssue(undefined);
    setPhase("preview");
    f.watchdog = setTimeout(() => { if (live(f)) discard("sourcesUnavailable"); }, 15_000);
    try {
      const review = await previewSources(request);
      if (!live(f)) return;
      clearTimeout(f.watchdog);
      f.expires = setTimeout(() => {
        if (live(f)) discard("sourcesChanged");
      }, review.expiresAtMs - Date.now());
      setView(review);
      setPhase(undefined);
    } catch (error) {
      if (live(f)) discard(error === "orch.error.invalidQuery" ? "sourcesInvalid" : "sourcesUnavailable");
    }
  }

  function monitor(f: Flight, visible: SourceView) {
    f.poll = setTimeout(async () => {
      if (!live(f)) return;
      f.watchdog = setTimeout(() => { if (live(f)) discard("sourcesChanged"); }, 4000);
      try {
        await checkSources(f.request, visible);
        clearTimeout(f.watchdog);
        if (live(f)) monitor(f, visible);
      } catch {
        if (live(f)) discard("sourcesChanged");
      }
    }, 2000);
  }

  async function decide(query: string, message: string) {
    const f = flight.current;
    if (!f || phase || f.deciding || !view?.challenge || !live(f) || query !== f.request.query
      || view.approvedCount !== f.spent.size) return;
    f.deciding = true;
    setPhase("consent");
    try {
      const ok = await confirmAppDialog({
        title: t("orchestration.sourcesTitle"), signal: f.controller.signal, message,
        confirmLabel: t(view.approvedCount + 1 === view.members.length
          ? "orchestration.sourcesLast" : "orchestration.sourcesAllow"),
      });
      if (!live(f)) return;
      if (!ok) return discard();
      if (Date.now() >= view.expiresAtMs) return discard("sourcesChanged");
      setPhase("approve");
      f.watchdog = setTimeout(() => { if (live(f)) discard("sourcesLost"); }, 12_000);
      const next = await approveSource(f.request, view, f.spent);
      if (!live(f)) return;
      if (next.results) {
        // Core gets the entire response for comparison before any hit is
        // shown. A successful check itself can return no references.
        await checkSources(f.request, next);
        if (!live(f)) return;
        monitor(f, next);
      }
      clearTimeout(f.watchdog);
      f.deciding = false;
      setView(next);
      setPhase(undefined);
    } catch {
      if (live(f)) discard("sourcesLost");
    }
  }

  async function verifyMatches() {
    const f = flight.current;
    if (!f || !live(f) || !view?.results || Date.now() >= view.expiresAtMs) throw new Error();
    await checkSources(f.request, view);
    if (!live(f) || Date.now() >= view.expiresAtMs) throw new Error();
  }

  return { view, phase, issue, discard, preview, decide, verifyMatches };
}
