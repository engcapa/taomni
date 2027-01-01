import { invoke } from "@tauri-apps/api/core";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  matchesDecision, validFrame, validPrompt, type PtyAction, type PtyFrame, type PtyTarget,
} from "../../lib/orchestration/ptyReview";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { FleetPtyCapture } from "./FleetPtyCapture";
import { finalScreen, markReported, recordProgress, reported } from "./ptyExitEvidence";

const command = "orchestration_pty_review";
const titles = {
  send: "orchestration.ptySend",
  accept: "orchestration.ptyAccept",
  fail: "orchestration.ptyFail",
} as const;
const shellLabels = {
  promptStart: "orchestration.ptyShellPrompt",
  commandStart: "orchestration.ptyShellCommand",
  outputStart: "orchestration.ptyShellOutput",
  commandEnd: "orchestration.ptyShellEnd",
} as const;
const labels = {
  waiting: "orchestration.ptyWaiting",
  sending: "orchestration.ptySending",
  written: "orchestration.ptyWritten",
  unknown: "orchestration.ptyUnknown",
  exited: "orchestration.ptyExit",
  invalid: "orchestration.ptyUnavailable",
  reportAccepted: "orchestration.ptyReported",
  expired: "orchestration.ptyExpired",
} as const;

export function FleetPtyReview({ owner, ...target }: PtyTarget & { owner: () => boolean }) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [history, setHistory] = useState(false);
  const [browsing, setBrowsing] = useState<symbol>();
  // A voluntarily closed capture may still have one rotating cursor in flight.
  // Its cleanup authority ends at the next screen read or subscription change.
  const capture = useRef<{ id: symbol; open: boolean } | null>(null);
  const restore = useRef(false);
  const [frame, setFrame] = useState<PtyFrame>();
  const [status, setStatus] = useState<keyof typeof labels>();
  const active = useRef(false);
  const dialog = useRef<AbortController | null>(null);
  const reading = useRef<HTMLButtonElement>(null);
  const receipt = useRef<HTMLParagraphElement>(null);
  const pending = useRef(false);
  const shellHintId = useId();
  const statusId = useId();
  const expired = useDeadline(frame?.expiresAtMs);
  const { preset, taskId, dispatchId, generation } = target;
  const request = { taskId, dispatchId, generation };
  const current = () => active.current && owner();
  const reportAccepted = reported(target);
  const message = reportAccepted ? "reportAccepted" : status;
  useLayoutEffect(() => {
    active.current = true;
    const off = useOrchestrationStore.subscribe((state, previous) => {
      if (!capture.current || state.subscriptionId === previous.subscriptionId) return;
      const { open } = capture.current;
      capture.current = null;
      if (open) {
        restore.current = true;
        clear();
      }
    });
    return () => {
      active.current = false;
      off();
      dialog.current?.abort();
    };
  }, []);
  useEffect(() => {
    if (expired) {
      dialog.current?.abort();
      capture.current = null;
      setBrowsing(undefined);
      setHistory(false);
      setFrame(undefined);
      setStatus("expired");
    }
    if (!busy && (status || expired) && document.activeElement === document.body) {
      (reportAccepted ? receipt.current : reading.current)?.focus({ preventScroll: true });
    }
  }, [status, expired, busy, reportAccepted]);

  useLayoutEffect(() => {
    if (!browsing && restore.current) {
      restore.current = false;
      reading.current?.focus({ preventScroll: true });
    }
  }, [browsing]);

  function clear() {
    setBrowsing(undefined);
    setHistory(false);
    setStatus(undefined);
    setFrame(undefined);
  }

  async function inspect(prompt?: string) {
    if (!current() || browsing || pending.current || reported(target)) return;
    const proposal = prompt !== undefined && frame ? { previous: frame, prompt } : undefined;
    if (prompt !== undefined && (history || !proposal || !proposal.previous.canPropose || expired || !validPrompt(prompt))) return;
    capture.current = null;
    pending.current = true;
    setBusy(true);
    clear();
    try {
      const args = proposal ? { ...request, propose: { prompt, review: proposal.previous.review } } : request;
      const view = await invoke<PtyFrame>(command, { request: args });
      if (!current()) return;
      const { tasks, runs } = useOrchestrationStore.getState();
      const task = tasks.find((row) => row.id === taskId && row.activeDispatchId === dispatchId);
      const objective = runs.find((row) => row.id === task?.runId)?.objective;
      if (!validFrame(view, target, proposal, objective)) throw new Error();
      if (view.expiresAtMs <= Date.now()) { setStatus("expired"); return; }
      const snapshot = structuredClone(view);
      const digest = snapshot.status === "exited" ? await finalScreen(snapshot) : undefined;
      if (!current()) return;
      if (snapshot.expiresAtMs <= Date.now()) { setStatus("expired"); return; }
      if (!recordProgress(target, snapshot.writtenCount, digest)) throw new Error();
      setFrame(snapshot);
      setStatus(snapshot.status);
    } catch {
      if (current()) setStatus("invalid");
    } finally {
      pending.current = false;
      if (active.current) setBusy(false);
    }
  }

  function funding(view: PtyFrame) {
    return view.turnNano ? t("orchestration.ptyAmount", { amount: view.turnNano }) : t("orchestration.ptyUnfunded");
  }

  async function decide(action: PtyAction) {
    if (pending.current || browsing || history || !frame || !current() || reported(target) || expired) return;
    if (action === "send" ? !frame.canSend : frame.status !== "exited" || (action === "accept" && !frame.canAccept)) return;
    pending.current = true;
    try {
      const title = t(titles[action]);
      const count = frame.maxInputs > 1 ? t("orchestration.ptyNext", {
        next: frame.writtenCount + 1, max: frame.maxInputs,
      }) + " " + funding(frame) + "\n" : "";
      const controller = new AbortController();
      dialog.current = controller;
      const confirmed = await confirmAppDialog({
        title, confirmLabel: title, danger: true, signal: controller.signal,
        message: action === "send" ? count + t("orchestration.ptyConfirmInput", {
          name: preset.name, version: preset.version, task: taskId, prompt: frame.prompt ?? "",
        }) : t("orchestration.ptyConfirmResult", { name: preset.name, task: taskId, code: frame.exitCode ?? "", result: title }),
      });
      if (!confirmed || controller.signal.aborted || !current()) return;
      if (Date.now() >= frame.expiresAtMs) { clear(); setStatus("invalid"); return; }
      setBusy(true);
      clear();
      const reply = await invoke(command, { request: {
        ...request, answer: { action, confirmed, review: frame.review },
      } });
      if (!current()) return;
      if (!matchesDecision(reply, target, frame, action)) throw new Error();
      if (action === "send") {
        if (!recordProgress(target, frame.writtenCount + 1)) throw new Error();
      } else markReported(target);
      setStatus(action === "send" ? "written" : "reportAccepted");
      if (action !== "send") await useOrchestrationStore.getState().refresh();
    } catch {
      if (current()) setStatus(action === "send" ? "unknown" : "invalid");
    } finally {
      dialog.current = null;
      pending.current = false;
      if (active.current) setBusy(false);
    }
  }

  if (browsing && frame && preset.captureBytes && !expired) {
    return <FleetPtyCapture key={frame.review} target={target} frame={frame}
      current={() => current() && capture.current?.id === browsing} close={() => {
        if (capture.current?.id !== browsing) return;
        capture.current.open = false;
        restore.current = true;
        clear();
      }} />;
  }

  return <fieldset data-testid="fleet-pty-review" disabled={busy}
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    <legend className="font-medium">{t("orchestration.ptyTitle")} · {preset.name} · {preset.version}</legend>
    <p>{t("orchestration.ptyExplanation")}</p>
    <Button ref={reading} busy={busy} disabled={reportAccepted} aria-describedby={reportAccepted ? statusId : undefined}
      data-testid="fleet-pty-read" onClick={() => void inspect()}>
      {t("orchestration.ptyRead")}
    </Button>
    {message && <p id={statusId} ref={receipt} tabIndex={reportAccepted ? -1 : undefined}
      role={message === "invalid" || message === "unknown" || message === "expired" ? "alert" : "status"}
      aria-describedby={frame?.shellHint && !expired ? shellHintId : undefined}
      data-testid="fleet-pty-status">
      {t(labels[message], { code: frame?.exitCode ?? "" })}
      {message === "exited" && frame && !frame.canAccept && " " + t(frame.exitCode !== 0
        ? "orchestration.ptyExitNonzero" : frame.writtenCount
          ? "orchestration.ptyExitUncertain" : "orchestration.ptyExitUnwritten")}
    </p>}
    {frame && !expired && <>
      <p data-testid="fleet-pty-size">{t("orchestration.ptyStats", { bytes: frame.bytes, hints: frame.hints })}
        {frame.truncated && (history || !frame.viewport) && " · " + t("orchestration.ptyTruncated")}</p>
      {frame.shellHint && <p id={shellHintId} data-testid="fleet-pty-shell-hint">
        {t("orchestration.ptyShellHint", {
          ordinal: frame.shellHint.ordinal,
          phase: t(shellLabels[frame.shellHint.phase]),
        })}
      </p>}
      <Output frame={frame} history={history} toggle={() => {
        if (current() && !pending.current) setHistory((show) => !show);
      }} />
      {preset.captureBytes && <Button data-testid="fleet-pty-capture-open" disabled={!frame.bytes || frame.status === "sending"}
        onClick={() => {
          if (!current() || pending.current) return;
          capture.current = { id: Symbol(), open: true };
          setBrowsing(capture.current.id);
        }}>{t("orchestration.ptyCaptureOpen")}</Button>}
      {frame.maxInputs > 1 && <p data-testid="fleet-pty-count">{t("orchestration.ptyCount", {
        count: frame.writtenCount, max: frame.maxInputs,
      })} · {funding(frame)}</p>}
      <div hidden={history} className={history ? "hidden" : "space-y-2"}>
        {frame.canPropose && <FollowUp key={frame.review} onReview={(line) => void inspect(line)} />}
        {frame.canSend && <>
          <p>{t("orchestration.ptyCheck")}</p>
          <pre data-testid="fleet-pty-prompt" className="whitespace-pre-wrap break-all font-mono">{frame.prompt}</pre>
          <Button data-testid="fleet-pty-send" variant="danger" onClick={() => void decide("send")}>
            {t(titles.send)}
          </Button>
        </>}
        {frame.status === "exited" && <div className="flex flex-wrap gap-2">
          <Button data-testid="fleet-pty-fail" aria-describedby={frame.canAccept ? undefined : statusId}
            onClick={() => void decide("fail")}>{t(titles.fail)}</Button>
          <Button data-testid="fleet-pty-accept" disabled={!frame.canAccept} aria-describedby={frame.canAccept ? undefined : statusId}
            onClick={() => void decide("accept")}>
            {t(titles.accept)}
          </Button>
        </div>}
      </div>
    </>}
  </fieldset>;
}

function Output({ frame, history, toggle }: { frame: PtyFrame; history: boolean; toggle: () => void }) {
  const t = useT();
  const id = useId();
  const grid = frame.viewport;
  const ref = useRef<HTMLPreElement>(null);
  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    if (!grid || history) {
      node.scrollTop = node.scrollHeight;
    } else {
      const anchor = grid.cursorVisible ? grid.cursorRow - 1 : grid.rows.findIndex((row) => row.trim());
      node.scrollTop = Math.max(0, anchor * node.scrollHeight / grid.rows.length - node.clientHeight / 2);
    }
  }, [grid, history, frame.review]);
  return <>
    {grid && <Button data-testid="fleet-pty-history" aria-controls={id} onClick={toggle}>
      {t(history ? "orchestration.ptyScreen" : "orchestration.ptyHistory")}
    </Button>}
    <div id={id} className="min-w-0 space-y-1">
      {history && <p>{t("orchestration.ptyOld")}</p>}
      {grid && !history ? <>
        <p data-testid="fleet-pty-position">
          {t(grid.alternate ? "orchestration.ptyAlternate" : "orchestration.ptyPrimary")} · {grid.cursorVisible
            ? t("orchestration.ptyCursor", { row: grid.cursorRow, column: grid.cursorColumn })
            : t("orchestration.ptyHidden")}
        </p>
        <pre ref={ref} tabIndex={0} dir="ltr" data-testid="fleet-pty-screen" aria-label={t("orchestration.ptyOutput")}
          className="max-h-64 overflow-auto whitespace-pre rounded bg-[var(--taomni-bg)] p-2 font-mono">
          {grid.rows.some((line) => line.trim()) ? grid.rows.join("\n") : t("orchestration.ptyEmpty")}
        </pre>
      </> : <pre ref={ref} tabIndex={0} dir="ltr" data-testid="fleet-pty-tail" aria-label={t("orchestration.ptyOutput")}
        className="max-h-64 overflow-auto whitespace-pre-wrap break-all rounded bg-[var(--taomni-bg)] p-2 font-mono">
        {frame.text || t("orchestration.ptyEmpty")}
      </pre>}
    </div>
  </>;
}

function FollowUp({ onReview }: { onReview: (line: string) => void }) {
  const t = useT();
  const id = useId();
  const [line, setLine] = useState("");
  const [composing, setComposing] = useState(false);
  const [rejected, setRejected] = useState(false);
  const invalid = rejected || (!!line && !validPrompt(line));
  const disabled = composing || !line || invalid;
  const discard = () => { setLine(""); setRejected(false); };

  return <div className="space-y-1">
    <label htmlFor={id} className="block font-medium">{t("orchestration.ptyFollow")}</label>
    <input id={id} data-testid="fleet-pty-follow" type="text" className="taomni-input w-full"
      aria-describedby={id + "-hint"} aria-invalid={invalid} value={line} autoComplete="off" spellCheck={false}
      onCompositionStart={() => setComposing(true)} onCompositionEnd={() => setComposing(false)}
      onChange={(e) => { setRejected(false); setLine(e.target.value); }}
      onDrop={(e) => { e.preventDefault(); discard(); setRejected(true); }}
      onPaste={(e) => {
        // A text input silently joins pasted lines. Reject before normalization.
        if (!validPrompt(e.clipboardData.getData("text/plain"))) {
          e.preventDefault();
          discard();
          setRejected(true);
        }
      }}
      onKeyDown={(e) => {
        if (composing || e.nativeEvent.isComposing || e.keyCode === 229) return;
        if (e.key === "Escape") {
          if (line || rejected) { e.preventDefault(); e.stopPropagation(); discard(); }
        } else if (e.key === "Enter") {
          e.preventDefault();
          e.stopPropagation();
          if (!disabled) onReview(line);
        }
      }} />
    <p id={id + "-hint"} role={invalid ? "alert" : undefined}>
      {t(invalid ? "orchestration.ptyInvalid" : "orchestration.ptyCheck")}
    </p>
    <Button data-testid="fleet-pty-preview" disabled={disabled} onClick={() => onReview(line)}>
      {t("orchestration.ptyPreview")}
    </Button>
  </div>;
}
