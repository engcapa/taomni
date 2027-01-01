import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { OrchestrationUiState } from "../../stores/orchestrationStore";
import { headerDiscovery, renameDiscovery } from "../../lib/orchestration/localPlan";
import { rename } from "../../lib/orchestration/languageJob";
import { eligibleRename } from "./FleetHeaderRenamePreview";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import { canApproveJob, decideJob, recipeNames, type WorkspaceAction } from "../../lib/orchestration/workspaceJob";
import { headerAction } from "../../lib/orchestration/languageHeader";
import {
  discardDiscovery, finishDiscovery, inspectEntry, readMember,
  type DiscoveredHeaders, type DiscoveryContext, type DiscoveryReview, type DiscoverySource,
} from "../../lib/orchestration/headerDiscovery";
import { useDeadline } from "./FleetApproval";
import { Button } from "../ui/Button";

interface Props {
  source: DiscoverySource;
  current: () => boolean;
  hold: (active: boolean) => void;
  busy: boolean;
  confirm: (selection: DiscoveredHeaders) => Promise<void>;
}

export function eligibleDiscovery(s: OrchestrationUiState, b: OperationBinding, action: WorkspaceAction, sub: string | null) {
  if (action === rename) return !s.settingsOpen && !s.newRunOpen
    && s.capabilities.includes(renameDiscovery) && eligibleRename(s, b, sub);
  if (!b.dispatchId || !sub || !headerAction(action) || s.subscriptionId !== sub || s.generation !== b.generation
    || s.windowLabel !== "main" || !s.connected || s.loading || s.error || s.page !== "feed" || s.selectedTaskId !== b.taskId
    || !s.capabilities.includes(headerDiscovery) || !s.capabilities.includes("lsp.publicHeader")
    || !s.capabilities.includes("lsp.publicHeaders")) return false;
  const matching = s.tasks.filter((t) => t.activeDispatchId === b.dispatchId);
  const selected = matching[0];
  return matching.length === 1 && selected.id === b.taskId && selected.slotHeld === true && !selected.planOnly
    && selected.state === "running" && selected.dispatchState === "active" && canApproveJob(selected, s.capabilities, action)
    && s.runs.some((r) => r.id === selected.runId && r.state === "active");
}

type Stage = "begin" | "read" | "finish" | "discard";
const notices = {
  expired: "orchestration.discoverExpired",
  discarded: "orchestration.discoverDiscarded",
  interrupted: "orchestration.discoverInterrupted",
  unavailable: "orchestration.discoverUnavailable",
} as const;

interface Opened {
  owner: DiscoveryContext;
  row: DiscoveryReview;
}

function release({ owner, row }: Opened) {
  void discardDiscovery(owner, row).catch(() => undefined);
}

// The parent keys this instance by the original task, query, owner and source.
// No consent is retained across a change in any of these fields.
export function FleetHeaderDiscovery({ source, current, busy, hold, confirm }: Props) {
  const t = useT();
  const [limit, setLimit] = useState(2);
  const [checked, setChecked] = useState(false);
  const [notice, setNotice] = useState<keyof typeof notices>();
  const [pending, setPending] = useState<Stage>();
  const [review, setReview] = useState<DiscoveryReview>();
  const held = useRef<Opened | undefined>(undefined);
  const version = useRef(0);
  const waiting = useRef(false);
  const leaving = useRef(false);
  const mounted = useRef(false);
  const focus = useRef(false);
  const accept = useRef<HTMLInputElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const expired = useDeadline(review?.expiresAtMs);
  const target = review?.target;
  const index = target?.discovery;
  const next = index?.next;
  const stage = !index ? "begin" : next ? "read" : "finish";

  function valid(ticket: number) {
    return mounted.current && version.current === ticket && current() && !document.hidden;
  }

  function reset(reason?: keyof typeof notices) {
    ++version.current;
    waiting.current = false;
    leaving.current = false;
    const previous = held.current;
    held.current = undefined;
    setPending(undefined);
    setReview(undefined);
    setNotice(reason);
    setChecked(false);
    hold(false);
    focus.current = true;
    if (previous) release(previous);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    const clear = () => {
      if (!leaving.current && (held.current || waiting.current)) reset("interrupted");
    };
    window.addEventListener("pagehide", clear);
    return () => {
      mounted.current = false;
      ++version.current;
      window.removeEventListener("pagehide", clear);
      if (held.current) release(held.current);
      held.current = undefined;
      hold(false);
    };
  }, [hold]);

  useLayoutEffect(() => {
    if (expired && !waiting.current && !leaving.current && held.current) {
      reset("expired");
      return;
    }
    if (pending && !busy && document.activeElement === document.body) cancel.current?.focus({ preventScroll: true });
    if (!busy && !pending && focus.current) {
      focus.current = false;
      accept.current?.focus({ preventScroll: true });
    }
  });

  useLayoutEffect(() => {
    if (!pending) return;
    const ticket = version.current;
    const timer = window.setTimeout(() => {
      if (mounted.current && version.current === ticket && !leaving.current) reset("interrupted");
    }, 10_000);
    return () => window.clearTimeout(timer);
  }, [pending]);

  async function advance(discard = false) {
    if (busy || leaving.current || !valid(version.current)) return;
    if (discard && waiting.current) {
      reset("interrupted");
      return;
    }
    const old = held.current;
    if (waiting.current || old?.row !== review || expired || (discard ? !old : !checked)) return;
    const owner = old?.owner ?? { ...source, limit };
    const ticket = ++version.current;
    const operation = discard ? "discard" : stage;
    held.current = undefined;
    waiting.current = true;
    hold(true);
    setChecked(false);
    setPending(operation);
    setNotice(undefined);
    try {
      if (operation === "discard" && old) {
        await discardDiscovery(owner, old.row);
        if (valid(ticket)) reset("discarded");
        return;
      }
      if (operation === "finish" && old) {
        const selection = await finishDiscovery(owner, old.row, checked);
        if (!valid(ticket)) {
          void decideJob(owner.binding, selection.approval.review, false).catch(() => undefined);
          return;
        }
        // The original owner review takes over cancellation and expiry now.
        leaving.current = true;
        setPending(undefined);
        setReview(undefined);
        await confirm(selection);
        if (mounted.current && ticket === version.current) reset();
        return;
      }
      const row = old ? await readMember(owner, old.row, checked) : await inspectEntry(owner, checked);
      if (!valid(ticket)) {
        release({ owner, row });
        return;
      }
      held.current = { owner, row };
      waiting.current = false;
      setReview(row);
      setPending(undefined);
      focus.current = true;
    } catch {
      if (mounted.current && ticket === version.current) reset(operation === "discard" ? "interrupted" : "unavailable");
    }
  }

  return <section className="min-w-0 space-y-2 break-words rounded border border-[var(--taomni-card-border)] p-3"
    data-testid="fleet-discover" onKeyDown={(e) => {
      if (e.nativeEvent.isComposing || e.keyCode === 229 || e.repeat || busy) return;
      if (e.key === "Enter" && e.target instanceof HTMLInputElement) {
        e.preventDefault();
        e.stopPropagation();
      }
      if (e.key === "Escape" && (review || pending)) {
        e.preventDefault();
        e.stopPropagation();
        void advance(true);
      }
    }}>
    <h5 className="font-medium">{t("orchestration.discoverTitle")}</h5>
    <p className="break-all" data-testid="fleet-discover-source">{t("orchestration.discoverSource", {
      agent: source.agentId, task: source.binding.taskId, dispatch: source.binding.dispatchId ?? "", run: source.runId,
      path: source.relativePath, recipe: t(recipeNames[source.recipe.recipe]), identifier: source.query.identifier,
      line: source.query.position.line + 1, column: source.query.position.character + 1,
    })}</p>
    {source.recipe.action === rename && <p data-testid="fleet-discover-rename" className="break-all font-medium">
      {t("orchestration.headerRenameProposal", { original: source.query.identifier, replacement: source.query.replacement ?? "" })}
    </p>}
    <label className="block">{t("orchestration.discoverLimit")}
      <select data-testid="fleet-discover-limit" disabled={busy || !!pending || !!review}
        className="taomni-input w-full" value={limit} onChange={(e) => {
          setLimit(Number(e.target.value));
          setChecked(false);
          setNotice(undefined);
        }}>
        {[1, 2, 3, 4, 5, 6, 7, 8].map((n) => <option key={n} value={n}>{n}</option>)}
      </select>
    </label>
    {review && target && index && <div className="min-w-0 space-y-2 break-all" data-testid="fleet-discover-index">
      <p>{t("orchestration.discoverSnapshot", { base: target.base, head: target.head, bytes: target.bytes, sha: target.sha256 })}</p>
      <ol data-testid="fleet-discover-members" className="space-y-1">
        {index.reviewed.map((file) => <li key={file.ordinal}>
          {t("orchestration.discoverMember", { ...file, sha: file.sha256 })}
        </li>)}
      </ol>
      <p>{t("orchestration.discoverTotal", { count: index.reviewed.length, limit,
        total: index.reviewed.reduce((total, file) => total + file.bytes, target.bytes),
        time: new Date(review.expiresAtMs).toLocaleTimeString(), digest: index.indexDigest })}</p>
      {next ? <p data-testid="fleet-discover-next">{t("orchestration.discoverNext", { ...next,
        from: next.parent ? index.reviewed[next.parent - 1].name : source.relativePath })}</p>
        : <p data-testid="fleet-discover-complete">{t("orchestration.discoverComplete")}</p>}
    </div>}
    {pending && <p data-testid="fleet-discover-pending" role="status">{t("orchestration.discoverPending")}</p>}
    {notice && <p data-testid="fleet-discover-notice" role={notice === "discarded" ? "status" : "alert"}>{t(notices[notice])}</p>}
    <label className="flex min-h-6 items-center gap-2 break-all">
      <input type="checkbox" data-testid="fleet-discover-public" className="taomni-checkbox" ref={accept}
        checked={checked} disabled={busy || !!pending || expired} onChange={(e) => setChecked(e.target.checked)} />
      {t(!index ? "orchestration.discoverConsentEntry" : next ? "orchestration.discoverConsentRead"
        : source.recipe.action === rename ? "orchestration.discoverRenameConsent"
          : "orchestration.discoverConsentFinish", { name: next?.name ?? source.relativePath, agent: source.agentId })}
    </label>
    <div className="flex flex-wrap gap-2">
      <Button variant="primary" busy={!!pending && pending !== "discard"} data-testid="fleet-discover-continue"
        disabled={busy || !!pending || !checked || expired} onClick={() => void advance()}>
        {t(!index ? "orchestration.discoverBegin" : next ? "orchestration.discoverRead" : "orchestration.discoverFinish")}
      </Button>
      {(review || pending) && <Button ref={cancel} data-testid="fleet-discover-discard" disabled={busy}
        onClick={() => void advance(true)}>{t(pending ? "orchestration.discoverStop" : "orchestration.discoverDiscard")}</Button>}
    </div>
  </section>;
}
