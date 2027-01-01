import { invoke } from "@tauri-apps/api/core";
import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  capturePageDigest, validCapturePage, validCaptureQuery, type CapturePage, type CaptureStep,
} from "../../lib/orchestration/ptyCapture";
import type { PtyFrame, PtyTarget } from "../../lib/orchestration/ptyReview";
import { Button } from "../ui/Button";

type Props = {
  target: PtyTarget;
  frame: PtyFrame;
  current: () => boolean;
  close: () => void;
};

type View =
  | { kind: "draft" | "failed" | "busy" }
  | { kind: "page"; result: CapturePage };

const command = "orchestration_pty_review";

function Matches({ text, query }: { text: string; query: string }) {
  if (!query) return <>{text}</>;
  const pieces = text.split(query);
  return <>{pieces.map((part, i) => <span key={i}>
    {!!i && <mark className="bg-[var(--taomni-accent)] text-[var(--taomni-bg)]">{query}</mark>}
    {part}
  </span>)}</>;
}

export function FleetPtyCapture({ target, frame, current, close }: Props) {
  const t = useT();
  const [query, setQuery] = useState("");
  const [view, setView] = useState<View>({ kind: "draft" });
  const input = useRef<HTMLInputElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const output = useRef<HTMLPreElement>(null);
  const active = useRef(false);
  const pending = useRef(false);
  const cursor = useRef<string | undefined>(undefined);
  const used = useRef(new Set<string>());
  const visited = useRef(new Map<number, string>());
  const serial = useRef(0);
  const { generation, taskId, dispatchId } = target;
  const valid = validCaptureQuery(query);
  const busy = view.kind === "busy";
  const page = view.kind === "page" ? view.result : undefined;

  function release(handle: string) {
    if (!current() || document.hidden || frame.expiresAtMs <= Date.now()) return;
    void invoke(command, { request: {
      generation, taskId, dispatchId, capture: { kind: "close", cursor: handle },
    } }).catch(() => {});
  }

  function retire() {
    serial.current++;
    const handle = cursor.current;
    cursor.current = undefined;
    if (handle) release(handle);
  }

  function leave() {
    if (!active.current) return;
    retire();
    close();
  }

  useLayoutEffect(() => {
    active.current = true;
    const hide = () => { if (document.hidden) leave(); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      active.current = false;
      document.removeEventListener("visibilitychange", hide);
      retire();
    };
  }, []);

  useLayoutEffect(() => {
    if (view.kind === "draft") input.current?.focus({ preventScroll: true });
    else if (page?.page) {
      const node = output.current;
      if (!node) return;
      node.scrollTop = 0;
      node.focus({ preventScroll: true });
    } else back.current?.focus({ preventScroll: true });
  }, [view]);

  useLayoutEffect(() => {
    if (!busy) return;
    const attempt = serial.current;
    const timer = window.setTimeout(() => {
      if (attempt !== serial.current || !active.current) return;
      retire();
      pending.current = false;
      setView({ kind: "failed" });
    }, 15_000);
    return () => window.clearTimeout(timer);
  }, [busy]);

  async function read(direction?: CaptureStep["direction"]) {
    if (!active.current || pending.current || document.hidden || !current() || !valid || frame.expiresAtMs <= Date.now()) return;
    const move = direction && page ? { direction, previous: page } : undefined;
    if (direction ? !move || cursor.current !== page?.cursor : view.kind !== "draft") return;
    const capture = move ? { kind: move.direction, cursor: move.previous.cursor }
      : { kind: "open", query, review: frame.review };
    const attempt = ++serial.current;
    const retired = () => attempt !== serial.current || !active.current;
    pending.current = true;
    setView({ kind: "busy" });
    try {
      const reply = await invoke<CapturePage>(command, { request: { generation, taskId, dispatchId, capture } });
      if (!current() || document.hidden) return;
      const result = { ...reply };
      if (!validCapturePage(result, target, frame, query, move) || used.current.has(result.cursor)) throw new Error();
      const prior = visited.current.get(result.page);
      // Closing the source cannot revoke a cursor Core has already rotated.
      // A late response can only release its own verified handle.
      if (retired() && !prior) return release(result.cursor);
      const digest = await capturePageDigest(result);
      if (!current() || document.hidden) return;
      if (frame.expiresAtMs <= Date.now() || (prior && prior !== digest)) throw new Error();
      if (retired()) return release(result.cursor);
      visited.current.set(result.page, digest);
      used.current.add(result.cursor);
      cursor.current = result.cursor;
      setView({ kind: "page", result });
    } catch {
      if (attempt === serial.current && active.current) {
        pending.current = false;
        retire();
        setView({ kind: "failed" });
      }
    } finally {
      if (attempt === serial.current) pending.current = false;
    }
  }

  return <fieldset aria-busy={busy} data-testid="fleet-pty-capture"
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs"
    onKeyDown={(e) => {
      if (e.key !== "Escape" || e.repeat || e.nativeEvent.isComposing || e.keyCode === 229) return;
      e.preventDefault();
      e.stopPropagation();
      leave();
    }}>
    <legend className="font-medium">{t("orchestration.ptyCaptureOpen")} · {target.preset.name} · {target.preset.version}</legend>
    <p>{t("orchestration.ptyCapturePlan")}</p>
    <p>{t("orchestration.ptyCaptureNotice")}</p>
    {view.kind === "draft" && <>
      <label className="block">{t("orchestration.ptyCaptureQuery")}
        <input className="taomni-input w-full" ref={input} data-testid="fleet-pty-capture-query" autoComplete="off"
          spellCheck={false} value={query} onChange={(e) => { if (!pending.current) setQuery(e.target.value); }}
          onKeyDown={(e) => {
            if (e.key !== "Enter" || e.nativeEvent.isComposing || e.keyCode === 229 || e.repeat
              || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
            e.preventDefault();
            e.stopPropagation();
            void read();
          }} />
      </label>
      {!valid && <p role="alert" data-testid="fleet-pty-capture-invalid">{t("orchestration.ptyCaptureInvalid")}</p>}
      <Button data-testid="fleet-pty-capture-read" disabled={!valid} onClick={() => void read()}>
        {t("orchestration.ptyCaptureRead")}
      </Button>
    </>}
    {busy && <p role="status">{t("orchestration.ptyCaptureBusy")}</p>}
    {view.kind === "failed" && <p role="alert" data-testid="fleet-pty-capture-error">{t("orchestration.ptyCaptureFailed")}</p>}
    {page && <>
      <p role="status" data-testid="fleet-pty-capture-info" className="break-words">
        {t("orchestration.ptyCaptureCount", { kept: page.retainedBytes, total: page.bytes })}
        {page.truncated && " · " + t("orchestration.ptyCaptureTrimmed")}
        {!!query && " · " + t("orchestration.ptyCaptureHits", { query, count: page.matches })}
      </p>
      {page.page ? <>
        <p data-testid="fleet-pty-capture-range">{t("orchestration.ptyCaptureRange", {
          page: page.page, count: page.pages, first: page.startByte + 1, last: page.startByte + new TextEncoder().encode(page.text).length,
        })}</p>
        <pre data-testid="fleet-pty-capture-text" ref={output} tabIndex={0} aria-label={t("orchestration.ptyCaptureOpen")}
          className="max-h-64 overflow-auto whitespace-pre-wrap break-all font-mono select-text">
          <Matches text={page.text} query={query} />
        </pre>
        <div className="flex flex-wrap gap-2">
          <Button data-testid="fleet-pty-capture-older" disabled={page.page <= 1} onClick={() => void read("older")}>
            {t("orchestration.ptyCaptureOlder")}
          </Button>
          <Button data-testid="fleet-pty-capture-newer" disabled={page.page >= page.pages} onClick={() => void read("newer")}>
            {t("orchestration.ptyCaptureNewer")}
          </Button>
        </div>
      </> : <p role="status" data-testid="fleet-pty-capture-empty">{t("orchestration.ptyCaptureEmpty")}</p>}
    </>}
    <Button ref={back} data-testid="fleet-pty-capture-close" onClick={leave}>
      {t("orchestration.ptyCaptureClose")}
    </Button>
  </fieldset>;
}
