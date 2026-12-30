import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  dismissLocation, locationCurrent, navigationGroups, revealLocation, reviewLocation, shortLine,
  type Audience, type Display, type Group, type Locations, type Review,
} from "../../lib/orchestration/headerNavigation";
import { headerNavigation } from "../../lib/orchestration/localPlan";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";
import type { JobRecord } from "../../lib/orchestration/workspaceJob";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

interface Props {
  binding: OperationBinding;
  subscription: string;
  locations: Locations;
  current: () => boolean;
  row: JobRecord;
}

const messages = {
  failed: "orchestration.navLineFailed",
  hidden: "orchestration.navLineHidden",
  expired: "orchestration.navLineExpired",
  cancelled: "orchestration.navLineDiscarded",
  uncertain: "orchestration.navLineUncertain",
} as const;

function eligible(p: Props, s: ReturnType<typeof fleet.getState>) {
  const selected = s.tasks.filter((task) => task.activeDispatchId === p.binding.dispatchId);
  const active = selected[0];
  return !!p.binding.dispatchId && selected.length === 1 && active.id === p.binding.taskId
    && active.slotHeld === true && !active.planOnly && active.state === "running" && active.dispatchState === "active"
    && s.connected && s.windowLabel === "main" && !s.loading && !s.error && s.page === "feed"
    && s.subscriptionId === p.subscription && s.generation === p.binding.generation
    && s.selectedTaskId === p.binding.taskId && s.capabilities.includes(headerNavigation)
    && s.capabilities.includes("lsp." + p.locations.view) && s.capabilities.includes(p.locations.action)
    && p.row.view === p.locations.view && p.row.operationId === p.locations.operationId
    && p.row.state === "ready" && p.row.exitCode === 0 && p.row.expiresAtMs > Date.now()
    && p.row.dispatchId === p.binding.dispatchId;
}

function unlocked(v: ReturnType<typeof vault.getState>) {
  return v.state === "unlocked" && !v.transitionPending && !v.requiresUnlock;
}

export function FleetHeaderNavigation(props: Props) {
  const enabled = fleet((s) => eligible(props, s));
  const task = fleet((s) => s.tasks.find((r) => r.id === props.binding.taskId));
  const canRead = vault(unlocked);
  const epoch = vault((v) => v.securityEpoch);
  if (!enabled || !task || task.activeDispatchId !== props.binding.dispatchId || !canRead || !props.current()) return null;
  const owner = { ...props.binding, subscriptionId: props.subscription, operationId: props.row.operationId,
    expiresAtMs: props.row.expiresAtMs, agentId: task.agentId, runId: task.runId };
  const key = JSON.stringify([owner, task.revision, epoch, props.locations.view]);
  return <Navigation key={key} {...props} initial={owner} epoch={epoch} />;
}

function Navigation(props: Props & { initial: Audience; epoch: number }) {
  const t = useT();
  const [owner] = useState(props.initial);
  const [groups] = useState(() => navigationGroups(props.locations));
  const [key, setKey] = useState("definition");
  const [index, setIndex] = useState(0);
  const [pending, setPending] = useState<"review" | "show">();
  const [offer, setOffer] = useState<Review>();
  const [checked, setChecked] = useState(false);
  const [display, setDisplay] = useState<Display>();
  const [notice, setNotice] = useState<keyof typeof messages>();
  const held = useRef<Review | Display | undefined>(undefined);
  const ticket = useRef(0);
  const active = useRef(false);
  const waiting = useRef(false);
  const focus = useRef<"review" | "discard" | "hide" | undefined>(undefined);
  const busy = useRef<HTMLParagraphElement>(null);
  const review = useRef<HTMLButtonElement>(null);
  const discard = useRef<HTMLButtonElement>(null);
  const hide = useRef<HTMLButtonElement>(null);
  const caption = useId();
  const group = groups.find((g) => g.key === key) ?? groups[0];
  const choice = group.choices[index];
  const expired = useDeadline(display?.expiresAtMs ?? offer?.expiresAtMs);
  const locked = !!pending || !!display || !!offer;

  function valid(version: number) {
    const v = vault.getState();
    return active.current && version === ticket.current && props.current() && eligible(props, fleet.getState())
      && v.securityEpoch === props.epoch && unlocked(v) && document.visibilityState !== "hidden";
  }

  function reset(message?: keyof typeof messages, returnFocus = true) {
    ++ticket.current;
    waiting.current = false;
    const old = held.current;
    held.current = undefined;
    setDisplay(undefined);
    setOffer(undefined);
    setChecked(false);
    setPending(undefined);
    setNotice(message);
    if (returnFocus) focus.current = "review";
    if (old) void dismissLocation(owner, old).catch(() => {});
  }

  useLayoutEffect(() => {
    active.current = true;
    const clear = () => {
      if (held.current || waiting.current) reset("hidden", false);
    };
    const visibility = () => { if (document.hidden) clear(); };
    window.addEventListener("blur", clear);
    window.addEventListener("pagehide", clear);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      active.current = false;
      ++ticket.current;
      window.removeEventListener("blur", clear);
      window.removeEventListener("pagehide", clear);
      document.removeEventListener("visibilitychange", visibility);
      const old = held.current;
      held.current = undefined;
      if (old) void dismissLocation(owner, old).catch(() => {});
    };
  }, [owner]);

  useLayoutEffect(() => {
    if (expired && held.current) {
      reset("expired");
      return;
    }
    if (!pending && focus.current) {
      const target = { review, discard, hide }[focus.current];
      focus.current = undefined;
      target.current?.focus({ preventScroll: true });
    }
  });

  useLayoutEffect(() => {
    if (!pending) return;
    const version = ticket.current;
    busy.current?.focus({ preventScroll: true });
    const timer = window.setTimeout(() => {
      if (active.current && ticket.current === version) reset(pending === "show" ? "uncertain" : "failed");
    }, 5_000);
    return () => window.clearTimeout(timer);
  }, [pending]);

  useEffect(() => {
    if (!display) return;
    const version = ticket.current;
    let disposed = false;
    let deadline: number | undefined;
    const check = async () => {
      deadline = window.setTimeout(() => {
        if (!disposed && ticket.current === version) reset("hidden");
      }, 1_500);
      try {
        if (!valid(version)) throw new Error();
        await locationCurrent(owner, display);
        if (!disposed && valid(version)) {
          timer = window.setTimeout(() => void check(), 750);
          return;
        }
      } catch {
        // A failed status read cannot revive a code line.
      } finally {
        window.clearTimeout(deadline);
      }
      if (!disposed && ticket.current === version) reset("hidden");
    };
    let timer = window.setTimeout(() => void check(), 750);
    return () => {
      disposed = true;
      window.clearTimeout(deadline);
      window.clearTimeout(timer);
    };
  }, [owner, display]);

  async function perform(show: boolean) {
    if (waiting.current || !valid(ticket.current) || display || !shortLine(choice)
      || (show ? !checked || !offer || expired : !!offer)) return;
    const version = ++ticket.current;
    waiting.current = true;
    setPending(show ? "show" : "review");
    setNotice(undefined);
    if (show) {
      held.current = undefined;
      setOffer(undefined);
      setChecked(false);
    }
    try {
      const result = show && offer ? await revealLocation(owner, offer, checked)
        : await reviewLocation(owner, props.locations, choice);
      if (!valid(version) || result.expiresAtMs <= Date.now()) {
        void dismissLocation(owner, result).catch(() => {});
        if (active.current && ticket.current === version) reset("expired");
        return;
      }
      held.current = result;
      if (result.status === "visible") {
        setDisplay(result);
        focus.current = "hide";
      } else {
        setOffer(result);
        focus.current = "discard";
      }
    } catch {
      if (active.current && ticket.current === version) reset(show ? "uncertain" : "failed");
    } finally {
      if (active.current && ticket.current === version) {
        waiting.current = false;
        setPending(undefined);
      }
    }
  }

  function groupLabel(g: Group) {
    const { ordinal, kind } = g.choices[0];
    if (kind === "origin") return t("orchestration.navLineOrigin");
    if (kind === "definition") return t("orchestration.navLineDefinition", { ordinal });
    return ordinal === 0 ? t("orchestration.navLineSource", { count: g.choices.length })
      : t("orchestration.navLineReferences", { ordinal, count: g.choices.length });
  }

  const position = t("orchestration.headerPosition", {
    line: choice.line + 1, from: choice.character + 1, to: choice.character + choice.identifier.length,
  });
  return <section data-testid="fleet-line" className="space-y-2 break-words" aria-labelledby={caption}
    aria-busy={!!pending} onKeyDown={(event) => {
      if (event.key !== "Escape" || !locked) return;
      event.stopPropagation();
      if (event.repeat || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
      event.preventDefault();
      reset(pending === "show" ? "uncertain" : display ? "hidden" : "cancelled");
    }}>
    <h5 id={caption} className="font-medium">{t("orchestration.navLineTitle")}</h5>
    <p>{t("orchestration.navLineScope")}</p>
    <label className="block">{t("orchestration.navLineGroup")}
      <select className="taomni-input w-full" data-testid="fleet-line-group" value={group.key} disabled={locked}
        onChange={(e) => {
          if (locked || !groups.some((g) => g.key === e.target.value)) return;
          setKey(e.target.value);
          setIndex(0);
          setNotice(undefined);
        }}>
        {groups.map((g) => <option key={g.key} value={g.key}>{groupLabel(g)}</option>)}
      </select>
    </label>
    <p role="status" data-testid="fleet-line-position">{t("orchestration.navLinePosition", {
      name: choice.identifier, index: index + 1, count: group.choices.length, position,
    })}</p>
    {group.choices.length > 1 && <div className="flex flex-wrap gap-2">
      <Button data-testid="fleet-line-prev" disabled={locked || index === 0}
        onClick={() => { setIndex(index - 1); setNotice(undefined); }}>{t("orchestration.navLinePrev")}</Button>
      <Button data-testid="fleet-line-next" disabled={locked || index + 1 >= group.choices.length}
        onClick={() => { setIndex(index + 1); setNotice(undefined); }}>{t("orchestration.navLineNext")}</Button>
    </div>}
    {!shortLine(choice) && <p role="alert">{t("orchestration.navLineFailed")}</p>}
    {!locked && <Button data-testid="fleet-line-review" ref={review} disabled={!shortLine(choice)}
      onClick={() => void perform(false)}>{t("orchestration.navLineReview")}</Button>}
    {pending && <p ref={busy} tabIndex={-1} role="status">{t("orchestration.navLineBusy")}</p>}
    {offer && !expired && <fieldset data-testid="fleet-line-offer" className="space-y-2">
      <legend>{t("orchestration.navLineDecision")}</legend>
      <p>{t("orchestration.navLineFile", { name: offer.target.fileName, position })}</p>
      <p className="break-all">{t("orchestration.navLineProof", {
        sha: choice.sha256, manifest: offer.target.manifestDigest,
      })}</p>
      <p>{t("orchestration.navLineOwner", { run: owner.runId, task: owner.taskId,
        dispatch: owner.dispatchId ?? "", agent: owner.agentId, time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-line-public"
          checked={checked} onChange={(e) => setChecked(e.target.checked)} />
        <span>{t("orchestration.navLineConfirm")}</span>
      </label>
      <div className="flex flex-wrap gap-2">
        <Button ref={discard} data-testid="fleet-line-discard" onClick={() => reset("cancelled")}>
          {t("orchestration.navLineCancel")}
        </Button>
        <Button variant="primary" data-testid="fleet-line-show" disabled={!checked} onClick={() => void perform(true)}>
          {t("orchestration.navLineShow")}
        </Button>
      </div>
    </fieldset>}
    {display && !expired && <div data-testid="fleet-line-visible" className="space-y-2">
      <p>{t("orchestration.navLineVisible", { time: new Date(display.expiresAtMs).toLocaleTimeString() })}</p>
      <pre className="taomni-mono whitespace-pre-wrap break-all rounded bg-[var(--taomni-hover)] p-2" dir="ltr">
        <code data-testid="fleet-line-code">{display.text.slice(0, choice.character)}<strong
          className="bg-[var(--taomni-selected)] text-[var(--taomni-accent)] underline"
          data-testid="fleet-line-hit">{choice.identifier}</strong>{display.text.slice(choice.character + choice.identifier.length)}</code>
      </pre>
      <Button ref={hide} data-testid="fleet-line-hide" onClick={() => reset("hidden")}>
        {t("orchestration.navLineHide")}
      </Button>
    </div>}
    {notice && <p role={notice === "failed" || notice === "uncertain" ? "alert" : "status"}
      data-testid="fleet-line-message">{t(messages[notice])}</p>}
  </section>;
}
