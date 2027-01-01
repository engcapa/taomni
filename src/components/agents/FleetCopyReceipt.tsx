import { useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import {
  dismissCopyReceipt, dismissStage, inspectCopyReceipt, inspectStage, registerCopyReceipt, registrationReadback,
  reviewCopyReceipt, reviewStage, stageResultUnknown, type StagePreview, type StageReadback, type StageScope,
  type ConflictSide, type ReceiptPreview, type ReceiptScope, type RecoveryOwner, type RegisteredCopy, type UnconfirmedStage,
} from "../../lib/orchestration/stageRecovery";
import type { Inventory } from "../../lib/orchestration/worktreeRecovery";
import { Button } from "../ui/Button";
import { stageTimeValid } from "../../lib/orchestration/stageWindow";
import { useStageDeadline } from "./useStageDeadline";

interface Props {
  owner: RecoveryOwner;
  page: Inventory;
  prior: UnconfirmedStage;
  side?: ConflictSide;
  live: () => boolean;
  focusCancel: () => void;
  lock: () => (() => void) | undefined;
}

const labels = {
  unproven: "orchestration.stageReceiptUnproven",
  changed: "orchestration.stageReceiptChanged",
  unknown: "orchestration.stageReceiptUnknown",
  expired: "orchestration.stageCopyExpired",
} as const;
type Step = "inspect" | "review" | "register";
type Notice = keyof typeof labels;
type Pending = ReceiptScope | ReceiptPreview;
const date = (ms: number) => new Date(ms).toLocaleString(getLocale());

// This is a different owner decision inside the existing recovery dialog.
// It has no Save button or file path. The original modal owns cancellation.
export function FleetCopyReceipt({ owner, page, prior, side, live, focusCancel, lock }: Props) {
  const t = useT();
  const [scope, setScope] = useState<ReceiptScope>();
  const [view, setView] = useState<ReceiptPreview>();
  const [saved, setSaved] = useState<RegisteredCopy>();
  const [check, setCheck] = useState<StageReadback>();
  const [read, setRead] = useState(false);
  const [approved, setApproved] = useState(false);
  const [recordOnly, setRecordOnly] = useState(false);
  const [notice, setNotice] = useState<Notice>();
  const [busy, setBusy] = useState<Step>();
  const pending = useRef<Step | undefined>(undefined);
  const held = useRef<Pending | undefined>(undefined);
  const sequence = useRef(0);
  const mounted = useRef(false);
  const expired = useStageDeadline(scope);

  function current(id: number) {
    return mounted.current && sequence.current === id && live();
  }

  function dismiss(ticket?: Pending) {
    if (ticket) void dismissCopyReceipt(owner, ticket, side).catch(() => undefined);
  }

  function clear() {
    held.current = undefined;
    setRead(false);
    setApproved(false);
    setRecordOnly(false);
    setScope(undefined);
    setView(undefined);
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      ++sequence.current;
      if (pending.current !== "register") dismiss(held.current);
    };
  }, [owner.generation, owner.runId, owner.subscriptionId, prior, side]);

  useLayoutEffect(() => {
    if (!expired || pending.current === "register") return;
    ++sequence.current;
    dismiss(held.current);
    pending.current = undefined;
    setBusy(undefined);
    clear();
    setNotice("expired");
  }, [expired]);

  useLayoutEffect(() => {
    if (!busy) focusCancel();
  }, [busy, notice, scope, view, saved]);

  async function act(step: Step) {
    if (pending.current || saved || notice || expired || !live()) return;
    if (step === "inspect" && (scope || held.current)) return;
    if (step === "review" && (!scope || view || !read || held.current !== scope)) return;
    if (step === "register" && (!scope || !view || held.current !== view || !approved || !recordOnly)) return;
    const release = step === "register" ? lock() : undefined;
    if (step === "register" && !release) return;
    const id = ++sequence.current;
    pending.current = step;
    setBusy(step);
    try {
      if (step === "inspect") {
        const result = await inspectCopyReceipt(owner, prior, side);
        if (!current(id)) {
          if (result.status === "receiptScope") dismiss(result);
          return;
        }
        if (result.status === "unproven") {
          setNotice("unproven");
          return;
        }
        held.current = result;
        setScope(result);
      } else if (step === "review" && scope) {
        const result = await reviewCopyReceipt(owner, scope, read, side);
        if (!current(id)) {
          dismiss(result);
          return;
        }
        held.current = result;
        setRead(false);
        setView(result);
      } else if (step === "register" && scope && view) {
        clear();
        const result = await registerCopyReceipt(owner, scope, view, {
          public: approved, receiptOnly: recordOnly,
        }, () => current(id), side);
        if (current(id)) setSaved(result);
      }
    } catch {
      if (!current(id)) return;
      const unknown = step === "register" && view && stageResultUnknown(view);
      if (unknown && scope && view) setCheck(registrationReadback(scope, view, side));
      else dismiss(step === "register" ? view : held.current);
      clear();
      setNotice(unknown ? "unknown" : scope && !stageTimeValid(scope) ? "expired" : "changed");
    } finally {
      release?.();
      if (mounted.current && sequence.current === id) {
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  if (check) return <RegistrationReadback original={check} owner={owner} page={page}
    side={side} live={live} focusCancel={focusCancel} />;

  return (
    <section className="space-y-3 break-words" aria-busy={!!busy}>
      {!scope && !notice && !saved && busy !== "register" && <>
        <p role="alert" data-testid="fleet-receipt-warning">{t("orchestration.stageReceiptRisk")}</p>
        <Button data-testid="fleet-receipt-check" busy={busy === "inspect"} disabled={!!busy}
          onClick={() => void act("inspect")}>{t("orchestration.stageReceiptCheck")}</Button>
      </>}
      {scope && !expired && live() && <>
        <p data-testid="fleet-receipt-origin" className="select-text break-all">
          {t("orchestration.stageReceiptDetails", {
            task: scope.taskId, dispatch: scope.dispatchId, checkout: scope.worktreeId, format: scope.format, position: scope.position,
          })}
        </p>
        <p data-testid="fleet-receipt-times">{t("orchestration.stageReceiptTimes", {
          authorized: date(scope.authorizedAtMs), flushed: date(scope.flushedAtMs), expiry: date(scope.expiresAtMs),
        })}</p>
        {!view ? <>
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-receipt-read" checked={read}
              disabled={!!busy} onChange={(e) => setRead(e.target.checked)} />
            {t("orchestration.stageReceiptRead")}
          </label>
          <Button data-testid="fleet-receipt-review" disabled={!read || !!busy} busy={busy === "review"}
            onClick={() => void act("review")}>{t("orchestration.stageReceiptReview")}</Button>
        </> : <>
          <p data-testid="fleet-receipt-match" role="status">{t("orchestration.stageReceiptMatch")}</p>
          <p data-testid="fleet-receipt-size">
            {t(view.onlyStaged ? "orchestration.stageCopyOnly" : "orchestration.stageCopySeparate", { bytes: view.bytes })}
          </p>
          <pre data-testid="fleet-receipt-text" tabIndex={0} aria-label={t("orchestration.stageReceiptText")}
            className="max-h-56 select-text overflow-auto whitespace-pre-wrap break-all">{view.text}</pre>
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-receipt-public" checked={approved}
              disabled={!!busy} onChange={(e) => setApproved(e.target.checked)} />
            {t("orchestration.stageReceiptPublic")}
          </label>
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-receipt-only" checked={recordOnly}
              disabled={!!busy} onChange={(e) => setRecordOnly(e.target.checked)} />
            {t("orchestration.stageReceiptOnly")}
          </label>
          <Button data-testid="fleet-receipt-register" variant="primary" disabled={!approved || !recordOnly || !!busy}
            onClick={() => void act("register")}>{t("orchestration.stageReceiptRegister")}</Button>
        </>}
      </>}
      {busy && <p data-testid="fleet-receipt-progress" role="status">{t(
        busy === "register" ? "orchestration.stageReceiptRecording" : "orchestration.stageReceiptChecking",
      )}</p>}
      {saved && <p data-testid="fleet-receipt-saved" role="status">{t("orchestration.stageReceiptRegistered", {
        time: date(saved.registeredAtMs), flushed: date(saved.flushedAtMs), bytes: saved.bytes, position: saved.position,
      })}</p>}
      {notice && <p data-testid="fleet-receipt-alert" role="alert">{t(labels[notice])}</p>}
    </section>
  );
}

type ReadbackProps = Pick<Props, "owner" | "page" | "side" | "live" | "focusCancel"> & { original: StageReadback };
const readbackLabels = {
  unknown: "orchestration.stageReceiptReadbackUnknown",
  missing: "orchestration.stageReceiptReadbackMissing",
  expired: "orchestration.stageReceiptReadbackExpired",
} as const;

// The registration decision has been consumed. Only inspect the original
// operation, then ask separately before opening an already recorded copy.
function RegistrationReadback({ original, owner, page, side, live, focusCancel }: ReadbackProps) {
  const t = useT();
  const [scope, setScope] = useState<StageScope>();
  const [opened, setOpened] = useState<StagePreview>();
  const [read, setRead] = useState(false);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<keyof typeof readbackLabels>("unknown");
  const sequence = useRef(0);
  const pending = useRef(false);
  const held = useRef<StageScope | undefined>(undefined);
  const expired = useStageDeadline(scope);

  function dismiss(ticket?: StageScope) {
    if (ticket) void dismissStage(owner, ticket, side).catch(() => undefined);
  }

  function retire() {
    ++sequence.current;
    pending.current = false;
    dismiss(held.current);
    held.current = undefined;
  }

  function reset(reason: keyof typeof readbackLabels) {
    retire();
    setBusy(false);
    setRead(false);
    setScope(undefined);
    setOpened(undefined);
    setNotice(reason);
  }

  useLayoutEffect(() => retire, [owner.generation, owner.runId, owner.subscriptionId, original, side]);
  useLayoutEffect(() => {
    if (expired) reset("expired");
  }, [expired]);
  useLayoutEffect(() => {
    if (!busy) focusCancel();
  }, [busy, notice, scope, opened]);

  async function verify() {
    if (pending.current || opened || expired || !live() || (scope && (!read || held.current !== scope))) return;
    const id = ++sequence.current;
    const current = () => sequence.current === id && live();
    pending.current = true;
    setBusy(true);
    try {
      if (!scope) {
        const row = page.items.find((item) => item.worktreeId === original.worktreeId);
        if (!row || page.runId !== owner.runId || page.generation !== owner.generation) throw new Error();
        const result = await inspectStage(owner, row, page.archivedAtMs, side, original);
        if (result.status !== "scope") throw new Error();
        if (!current()) {
          dismiss(result);
          return;
        }
        held.current = result;
        setScope(result);
      } else {
        const result = await reviewStage(owner, scope, side);
        if (!current()) return;
        if (result.status !== "opened" || result.storedAtMs === null) throw new Error();
        held.current = undefined;
        setRead(false);
        setOpened(result);
      }
    } catch {
      if (current()) reset(scope && !stageTimeValid(scope) ? "expired" : "missing");
    } finally {
      if (sequence.current === id) {
        pending.current = false;
        setBusy(false);
      }
    }
  }

  if (!live() || expired) return null;
  return (
    <section className="space-y-3 break-words" aria-busy={busy}>
      {!scope ? <>
        <p data-testid="fleet-receipt-alert" role="alert">{t(readbackLabels[notice])}</p>
        <Button data-testid="fleet-receipt-recheck" disabled={busy} busy={busy}
          onClick={() => void verify()}>{t("orchestration.stageReceiptRecheck")}</Button>
      </> : <>
        <p data-testid="fleet-receipt-readback-scope" className="select-text break-all">
          {t("orchestration.stageReceiptDetails", {
            task: scope.taskId, dispatch: scope.dispatchId, checkout: scope.worktreeId, format: scope.format, position: scope.position,
          })}
        </p>
        {!opened ? <>
          <p>{t("orchestration.stageReceiptReadbackScope", { expiry: date(scope.expiresAtMs) })}</p>
          <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid="fleet-receipt-readback-read" checked={read}
              disabled={busy} onChange={(event) => setRead(event.target.checked)} />
            {t("orchestration.stageReceiptRead")}
          </label>
          <Button data-testid="fleet-receipt-readback-open" disabled={!read || busy} busy={busy}
            onClick={() => void verify()}>{t("orchestration.stageCopyReview")}</Button>
        </> : opened.storedAtMs !== null && <>
          <p data-testid="fleet-receipt-readback-result" role="status">
            {t("orchestration.stageReceiptReadbackResult", {
              time: date(opened.storedAtMs), bytes: opened.bytes, position: opened.position,
            })}
          </p>
          <pre data-testid="fleet-receipt-readback-text" tabIndex={0} aria-label={t("orchestration.stageReceiptText")}
            className="max-h-56 select-text overflow-auto whitespace-pre-wrap break-all">{opened.text}</pre>
        </>}
      </>}
      {busy && <p data-testid="fleet-receipt-progress" role="status">{t("orchestration.stageReceiptChecking")}</p>}
    </section>
  );
}
