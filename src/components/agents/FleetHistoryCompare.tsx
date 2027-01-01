import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  checkComparison, clearComparison, comparisonRun, previewComparison, sameRun, searchComparison,
  type ComparisonMember, type ComparisonRequest, type ComparisonRun, type ComparisonView,
} from "../../lib/orchestration/historyComparison";
import { allowedQuery, type HistoryIndex } from "../../lib/orchestration/historySearch";
import type { OrchestrationRun } from "../../lib/orchestration/ipc";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { FleetHistoryMatches } from "./FleetHistoryMatches";

interface Props {
  generation: string;
  epoch: number;
  runId: string;
  anchor: HistoryIndex;
  sourceLabel: string;
}
interface Flight {
  request: ComparisonRequest;
  controller: AbortController;
  confirming?: boolean;
  timer?: ReturnType<typeof setTimeout>;
  poll?: ReturnType<typeof setTimeout>;
  watchdog?: ReturnType<typeof setTimeout>;
}
type Issue = "groupUnavailable" | "groupChanged" | "groupLost" | "indexInvalid";
type Phase = "preview" | "consent" | "search";

function current(f: Flight, epoch: number) {
  const owner = fleet.getState();
  const security = vault.getState();
  const { selection, caller } = f.request;
  return !f.controller.signal.aborted && owner.windowLabel === "main" && owner.connected
    && owner.generation === caller.generation && owner.subscriptionId === caller.subscriptionId
    && owner.capabilities.includes("history.compare") && owner.capabilities.includes("run.tools")
    && security.securityEpoch === epoch && security.state !== "locked"
    && !security.requiresUnlock && !security.transitionPending
    && selection.runs.every((entry) => {
      const matches = owner.runs.filter((r) => r.id === entry.runId);
      return matches.length === 1 && matches[0].projectId === selection.projectId
        && sameRun(comparisonRun(matches[0]), entry);
    });
}

function withdraw(f: Flight) {
  f.controller.abort();
  clearTimeout(f.timer);
  clearTimeout(f.poll);
  clearTimeout(f.watchdog);
  // This context is retired locally even if the owner's subscription ended.
  // Never retry the read or reuse a nonce when a close receipt is lost.
  void clearComparison(f.request.caller).catch(() => undefined);
}

export function FleetHistoryCompare(props: Props) {
  const runs = fleet((s) => s.runs);
  const subscription = fleet((s) => s.subscriptionId);
  const permit = fleet((s) => s.connected && s.windowLabel === "main" && s.generation === props.generation
    && s.capabilities.includes("run.tools") && s.capabilities.includes("history.compare"));
  const unlocked = vault((s) => s.securityEpoch === props.epoch && s.state !== "locked"
    && !s.requiresUnlock && !s.transitionPending);
  if (!permit || !subscription || !unlocked) return null;
  const anchor = runs.find((run) => run.id === props.runId);
  if (!anchor || runs.filter((run) => run.id === props.runId).length !== 1) return null;
  const first = comparisonRun(anchor);
  if (!first) return null;
  const { generation, epoch, anchor: index } = props;
  return <Comparison key={JSON.stringify([generation, subscription, epoch, anchor.projectId, first, index])}
    {...props} first={first} subscription={subscription} project={anchor.projectId} runs={runs} />;
}

function Comparison({ runId, generation, epoch, sourceLabel, anchor, first, project, subscription, runs }: Props & {
  first: ComparisonRun; project: string; subscription: string; runs: OrchestrationRun[];
}) {
  const t = useT();
  const [chosen, setChosen] = useState<ComparisonRun[]>([]);
  const [next, setNext] = useState("");
  const [text, setText] = useState("");
  const [composing, setComposing] = useState(false);
  const [validated, setValidated] = useState("");
  const [view, setView] = useState<ComparisonView>();
  const [phase, setPhase] = useState<Phase>();
  const [issue, setIssue] = useState<Issue>();
  const input = useRef<HTMLInputElement>(null);
  const focus = useRef<HTMLElement | null>(null);
  const flight = useRef<Flight | null>(null);
  const help = useId();
  const errorId = useId();
  const duplicates = new Set<string>();
  const ids = new Set<string>();
  for (const run of runs) {
    if (ids.has(run.id)) duplicates.add(run.id);
    ids.add(run.id);
  }
  const peers = runs
    .filter((run) => run.projectId === project && run.id !== first.runId && !duplicates.has(run.id))
    .map(comparisonRun).filter((entry): entry is ComparisonRun => !!entry);
  const remaining = peers.filter((row) => !chosen.some((r) => r.runId === row.runId));
  const candidate = remaining.find((entry) => entry.runId === next);
  const intact = chosen.every((entry) => peers.some((row) => sameRun(row, entry)));
  const valid = !composing && !!text && allowedQuery(text);
  const invalid = (validated === text && !!text && !composing && !valid) || issue === "indexInvalid";

  const discard = useCallback((problem?: Issue) => {
    const previous = flight.current;
    flight.current = null;
    if (previous) withdraw(previous);
    setIssue(problem);
    setPhase(undefined);
    setView(undefined);
  }, []);

  useLayoutEffect(() => {
    if (!intact) {
      discard("groupChanged");
      setChosen([]);
      setNext("");
      setText("");
    } else if (!candidate && next) setNext("");
  }, [candidate, discard, intact, next]);

  useLayoutEffect(() => {
    function recheck() {
      if (flight.current && !current(flight.current, epoch)) {
        discard("groupChanged");
        setText("");
        setChosen([]);
        setNext("");
      }
    }
    const releaseFleet = fleet.subscribe(recheck);
    const releaseVault = vault.subscribe(recheck);
    return () => {
      releaseFleet();
      releaseVault();
      if (flight.current) withdraw(flight.current);
      flight.current = null;
    };
  }, [discard, epoch]);

  useLayoutEffect(() => {
    if (!focus.current || phase) return;
    const origin = focus.current;
    focus.current = null;
    const doc = origin.ownerDocument;
    if (doc.activeElement !== doc.body && doc.activeElement !== origin && doc.activeElement?.isConnected) return;
    const button = origin.isConnected && !origin.matches(":disabled") ? origin : input.current;
    button?.focus({ preventScroll: true });
  }, [phase, view]);

  useEffect(() => {
    if (composing) return;
    const timer = setTimeout(() => setValidated(text), 150);
    return () => clearTimeout(timer);
  }, [text, composing]);

  function live(f: Flight) {
    return flight.current === f && current(f, epoch);
  }

  function reset() {
    discard();
    setText("");
    setChosen([]);
    setNext("");
    focus.current = input.current;
    if (!phase) input.current?.focus({ preventScroll: true });
  }

  function identify(run: ComparisonRun) {
    const state = t(run.state === "active" ? "orchestration.groupActive" : "orchestration.groupSettled");
    return [run.runId, state, new Date(run.createdAtMs).toLocaleString()].join(" · ");
  }

  function status({ index }: ComparisonMember) {
    return t("orchestration.indexCounts", {
      status: t(index.state === "limited" ? "orchestration.indexLimited" : "orchestration.indexReady"),
      count: index.indexed, excluded: index.excluded,
    });
  }

  async function review(element: HTMLElement) {
    if (phase || flight.current || candidate || !intact || !chosen.length || !valid || invalid) return;
    const f: Flight = {
      request: {
        caller: { runId, generation, context: crypto.randomUUID(), subscriptionId: subscription },
        anchor, selection: { source: anchor.source, projectId: project, runs: [first, ...chosen] }, query: text,
      },
      controller: new AbortController(),
    };
    if (!current(f, epoch)) return;
    flight.current = f;
    focus.current = element;
    setIssue(undefined);
    setPhase("preview");
    f.timer = setTimeout(() => { if (live(f)) discard("groupUnavailable"); }, 15_000);
    try {
      const preview = await previewComparison(f.request);
      if (!live(f)) return;
      clearTimeout(f.timer);
      f.timer = setTimeout(() => { if (live(f)) discard("groupChanged"); }, preview.expiresAtMs - Date.now());
      setView(preview);
      setPhase(undefined);
    } catch (error) {
      if (live(f)) discard(error === "orch.error.invalidQuery" ? "indexInvalid" : "groupUnavailable");
    }
  }

  function monitor(f: Flight, preview: ComparisonView) {
    f.poll = setTimeout(async () => {
      if (!live(f)) return;
      f.watchdog = setTimeout(() => { if (live(f)) discard("groupChanged"); }, 4000);
      try {
        await checkComparison(f.request, preview);
        clearTimeout(f.watchdog);
        if (live(f)) monitor(f, preview);
      } catch {
        if (live(f)) discard("groupChanged");
      }
    }, 2000);
  }

  async function verifyMatches() {
    const f = flight.current;
    if (!f || !live(f) || !view?.results || Date.now() >= view.expiresAtMs) throw new Error();
    await checkComparison(f.request, { ...view, results: null });
    if (!live(f) || Date.now() >= view.expiresAtMs) throw new Error();
  }

  async function approve(element: HTMLElement) {
    const f = flight.current;
    const preview = view;
    if (!f || phase || f.confirming || !live(f) || !preview || preview.results || f.request.query !== text) return;
    f.confirming = true;
    const summary = preview.members.map((m) => [
      identify(m.run), m.index.indexRef, t("orchestration.groupVersion", { revision: m.index.revision }), status(m),
    ].join(" · ")).join("\n");
    focus.current = element;
    setPhase("consent");
    try {
      const ok = await confirmAppDialog({
        signal: f.controller.signal,
        title: t("orchestration.groupTitle"),
        message: t("orchestration.groupQuestion", { source: sourceLabel, query: text, summary }),
        confirmLabel: t("orchestration.groupAllow"),
      });
      if (!live(f)) return;
      if (!ok) return discard();
      setPhase("search");
      f.watchdog = setTimeout(() => { if (live(f)) discard("groupLost"); }, 12_000);
      const result = await searchComparison(f.request, preview);
      if (!live(f)) return;
      await checkComparison(f.request, preview);
      if (!live(f)) return;
      clearTimeout(f.watchdog);
      setPhase(undefined);
      setView(result);
      monitor(f, preview);
    } catch {
      if (live(f)) discard("groupLost");
    }
  }

  return <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3"
    data-testid="fleet-history-compare" aria-busy={!!phase}>
    <h4 className="font-medium">{t("orchestration.groupTitle")}</h4>
    <p>{t("orchestration.groupPolicy", { source: sourceLabel })}</p>
    <p className="break-all">{t("orchestration.groupAnchor", { run: identify(first) })}</p>
    <fieldset className="min-w-0 space-y-2" disabled={!!phase}>
      <legend>{t("orchestration.groupOrder")}</legend>
      <ol className="list-inside list-decimal break-all">
        {chosen.map((entry) => <li key={entry.runId}>{identify(entry)}</li>)}
      </ol>
      {!peers.length && <p>{t("orchestration.groupNone")}</p>}
      <label className="block">{t("orchestration.groupPeer")}
        <select data-testid="fleet-history-peer" value={candidate?.runId ?? ""} className="taomni-input w-full"
          disabled={chosen.length === 3 || !remaining.length}
          onChange={(e) => { discard(); setNext(e.target.value); }}>
          <option value="">{t("orchestration.groupPick")}</option>
          {remaining.map((run) => <option key={run.runId} value={run.runId}>{identify(run)}</option>)}
        </select>
      </label>
      <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-history-add" disabled={!candidate || chosen.length === 3}
          onClick={() => { if (candidate) { discard(); setChosen([...chosen, candidate]); setNext(""); } }}>
          {t("orchestration.groupAdd")}
        </Button>
        <Button data-testid="fleet-history-remove" disabled={!chosen.length}
          onClick={() => { discard(); setChosen(chosen.slice(0, -1)); setNext(""); }}>
          {t("orchestration.groupRemove")}
        </Button>
      </div>
      <label className="block">{t("orchestration.groupQuery")}
        <input type="search" className="taomni-input w-full" autoComplete="off" spellCheck={false}
          ref={input} value={text} aria-describedby={invalid ? [help, errorId].join(" ") : help} aria-invalid={invalid}
          aria-errormessage={invalid ? errorId : undefined} data-testid="fleet-history-query"
          onCompositionStart={() => { discard(); setComposing(true); }}
          onCompositionEnd={() => setComposing(false)}
          onChange={(e) => { discard(); setText(e.target.value); }}
          onKeyDown={(e) => {
            if (composing || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) {
              // Some WebViews clear isComposing before compositionend.
              // Keep the IME default without dismissing the parent dialog.
              if (e.key === "Escape" || e.key === "Enter") e.stopPropagation();
              return;
            }
            if (e.key === "Escape" && text) {
              e.preventDefault();
              e.stopPropagation();
              reset();
            }
            if (e.key === "Enter") {
              e.preventDefault();
              if (!e.repeat && !candidate) void review(e.currentTarget);
            }
          }} />
      </label>
      <p id={help} className="text-[var(--taomni-text-muted)]">{t("orchestration.groupHint")}</p>
      {view && intact && <div className="space-y-2 break-all" data-testid="fleet-history-review" role="status">
        <p>{t("orchestration.groupScope", { source: sourceLabel, query: text })}</p>
        <ol className="list-inside list-decimal">
          {view.members.map((m) => <li key={m.index.indexRef}>
            {identify(m.run)} · {t("orchestration.groupVersion", { revision: m.index.revision })}
            <p className="taomni-mono">{m.index.indexRef}</p>
            <p>{status(m)}</p>
          </li>)}
        </ol>
      </div>}
      {!view && <Button data-testid="fleet-history-review-open" busy={phase === "preview"}
        disabled={!valid || invalid || !chosen.length || !!candidate || !intact}
        onClick={(e) => void review(e.currentTarget)}>{t("orchestration.groupPreview")}</Button>}
      {view && !view.results && <Button data-testid="fleet-history-approve" busy={phase === "search"}
        onClick={(e) => void approve(e.currentTarget)}>{t("orchestration.groupConfirm")}</Button>}
    </fieldset>
    <Button data-testid="fleet-history-clear" onClick={reset}>
      {t(phase || (view && !view.results) ? "orchestration.groupCancel" : "orchestration.groupClear")}
    </Button>
    {(invalid || issue) && <p role="alert" id={errorId} data-testid="fleet-history-error"
      className="text-[var(--taomni-danger)]">{t(invalid ? "orchestration.indexInvalid"
        : issue === "groupUnavailable" ? "orchestration.groupUnavailable"
          : issue === "groupLost" ? "orchestration.groupLost" : "orchestration.groupChanged")}</p>}
    {view?.results && intact && <div data-testid="fleet-history-results" role="status" className="space-y-2">
      {view.results.map(({ runId: id, hits }, index) => <div key={id} className="break-all">
        <p>{t("orchestration.indexFound", { source: id, count: hits.entities.length })}</p>
        {!hits.entities.length && <p>{t("orchestration.indexEmpty")}</p>}
        <FleetHistoryMatches mode="compare" hits={hits} member={index + 1} runId={id}
          verify={verifyMatches} changed={() => { focus.current = input.current; discard("groupChanged"); }} />
        {hits.more && <p>{t("orchestration.indexMore")}</p>}
      </div>)}
    </div>}
  </section>;
}
