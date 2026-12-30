import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { knownFiles, type OfflineAnswer } from "../../lib/orchestration/acpOutput";
import { dismissTurnFile, pickTurnFile, type TurnPreview } from "../../lib/orchestration/acpTurnFile";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

const messages = {
  cancelled: "orchestration.turnFileCancelled",
  expired: "orchestration.turnFileExpired",
  refused: "orchestration.turnFileRefused",
  removed: "orchestration.turnFileRemoved",
  unknown: "orchestration.turnFileRemovalUnknown",
} as const;

export function useTurnSelection(answer: OfflineAnswer, enabled: boolean, series: boolean, revoke: () => void) {
  const [preview, setPreview] = useState<TurnPreview>();
  const [busy, setBusy] = useState(false);
  const [approved, setApproved] = useState(false);
  const [status, setStatus] = useState<keyof typeof messages>();
  const button = useRef<HTMLButtonElement>(null);
  const consent = useRef<HTMLInputElement>(null);
  const contents = useRef<HTMLDivElement>(null);
  const slot = useRef<TurnPreview | null>(null);
  const sequence = useRef(0);
  const picking = useRef(false);
  const expired = useDeadline(preview?.expiresAtMs);
  const prior = knownFiles(answer)[0];
  const [retained, setRetained] = useState(false);
  const retention = useRef<HTMLInputElement>(null);
  const needsRetention = !!prior && !!preview;

  useEffect(() => () => {
    sequence.current++;
    if (slot.current) void dismissTurnFile(answer, slot.current.added.release);
    slot.current = null;
    picking.current = false;
  }, [answer]);

  useEffect(() => {
    if (preview && expired) clear("expired");
  }, [expired, preview]);

  useEffect(() => {
    if (!busy && !document.hidden && (!document.activeElement || document.activeElement === document.body
      || document.activeElement === button.current)) {
      if (preview && !expired) contents.current?.focus({ preventScroll: true });
      else if (status) button.current?.focus({ preventScroll: true });
    }
  }, [busy, preview, status, expired]);

  function reset() {
    revoke();
    setApproved(false);
    setRetained(false);
  }

  function clear(reason: "expired" | "removed" = "removed") {
    const pending = slot.current;
    const id = ++sequence.current;
    slot.current = null;
    picking.current = false;
    setPreview(undefined);
    setBusy(false);
    reset();
    setStatus(reason);
    if (pending) {
      void dismissTurnFile(answer, pending.added.release).then((accepted) => {
        if (id === sequence.current && !accepted && reason === "removed") setStatus("unknown");
      });
    }
  }

  async function choose() {
    if (!enabled || document.hidden || picking.current || slot.current || (prior && !series)) return;
    const id = ++sequence.current;
    picking.current = true;
    setBusy(true);
    reset();
    setStatus(undefined);
    try {
      const selected = await pickTurnFile(answer, series);
      if (id !== sequence.current || document.hidden) {
        if (selected) void dismissTurnFile(answer, selected.added.release);
        return;
      }
      if (!selected) setStatus("cancelled");
      else {
        slot.current = selected;
        setPreview(selected);
      }
    } catch {
      if (id === sequence.current) setStatus("refused");
    } finally {
      if (id === sequence.current) {
        picking.current = false;
        setBusy(false);
      }
    }
  }

  function current() {
    if (picking.current) return false;
    if (!preview && !prior) return !slot.current;
    return enabled && approved && consent.current?.checked === true
      && (!needsRetention || (retained && retention.current?.checked === true))
      && (!preview || (slot.current === preview && preview.expiresAtMs > Date.now()));
  }

  function submit() {
    if (!current()) return false;
    // The native queue consumes or expires this selection. Do not race
    // confirmation with an unmount-time cancellation or repeat it.
    slot.current = null;
    return true;
  }

  function agree(value: boolean) {
    revoke();
    setApproved(value);
  }

  return { preview: expired ? undefined : preview, prior, busy, approved, status, expired,
    choose, button, contents, consent, agree, clear, submit, current, series, needsRetention, retained, retention,
    retain: (value: boolean) => { revoke(); setRetained(value); },
    reset: () => { setApproved(false); setRetained(false); } };
}

export function FleetAcpTurnFile({ selection, valid }: {
  selection: ReturnType<typeof useTurnSelection>;
  valid: boolean;
}) {
  const t = useT();
  const { preview, prior, busy, status } = selection;
  return <div className="min-w-0 space-y-2" data-testid="fleet-turn-file">
    {(!prior || selection.series) && !preview && <>
      <p>{t(selection.series ? "orchestration.turnSeriesHint" : "orchestration.turnFileHint")}</p>
      <Button ref={selection.button} variant="ghost" busy={busy} data-testid="fleet-turn-file-pick"
        onClick={() => void selection.choose()}>{t("orchestration.turnFilePick")}</Button>
    </>}
    {status && <p role={status === "refused" || status === "unknown" || status === "expired" ? "alert" : "status"}
      data-testid="fleet-turn-file-status">{t(messages[status])}</p>}
    {preview && <>
      <p className="break-all" data-testid="fleet-turn-file-name">{t("orchestration.turnFileName", {
        file: preview.relative, bytes: preview.added.bytes, turn: preview.added.turn,
        time: new Date(preview.expiresAtMs).toLocaleTimeString(),
      })}</p>
      <code className="block break-all" data-testid="fleet-turn-file-digest">SHA-256 {preview.digest}</code>
      <div ref={selection.contents} tabIndex={0} aria-label={t("orchestration.turnFileBody")} role="region"
        className="max-h-56 overflow-auto rounded bg-[var(--taomni-bg)] p-2" data-testid="fleet-turn-file-preview">
        <pre dir="auto" className="whitespace-pre-wrap break-all">{preview.text}</pre>
      </div>
      <Button variant="ghost" data-testid="fleet-turn-file-remove"
        onClick={() => selection.clear()}>{t("orchestration.turnFileRemove")}</Button>
    </>}
    {selection.needsRetention && <label className="flex min-h-6 items-start gap-2">
      <input ref={selection.retention} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-file-retain"
        checked={selection.retained} disabled={!valid || busy}
        onChange={(event) => selection.retain(event.target.checked)} />
      {t("orchestration.turnSeriesReuse")}
    </label>}
    {(preview || prior) && <label className="flex min-h-6 items-start gap-2">
      <input ref={selection.consent} type="checkbox" className="taomni-checkbox" data-testid="fleet-turn-file-agree"
        checked={selection.approved} disabled={!valid || busy}
        onChange={(event) => selection.agree(event.target.checked)} />
      {t(preview ? "orchestration.turnFileConsent" : selection.series ? "orchestration.turnSeriesReuse" : "orchestration.turnFileReuse")}
    </label>}
  </div>;
}
