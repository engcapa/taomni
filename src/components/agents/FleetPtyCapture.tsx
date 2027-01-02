import { invoke } from "@tauri-apps/api/core";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  captureMatchOffset, capturePageDigest, validCapturePage, validCaptureQuery, type CapturePage, type CaptureStep,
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
  | { kind: "page"; result: CapturePage; offset: number; index: number };

const command = "orchestration_pty_review";

function Matches({ text, query, index }: { text: string; query: string; index: number }) {
  if (!query) return <>{text}</>;
  const pieces = text.split(query);
  return <>{pieces.map((part, i) => <span key={i}>
    {!!i && <mark aria-current={i - 1 === index ? "true" : undefined}
      className={i - 1 === index
        ? "bg-[var(--taomni-accent)] text-[var(--taomni-bg)] underline decoration-double"
        : "bg-[var(--taomni-card-border)] text-[var(--taomni-text)]"}>{query}</mark>}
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
  const positionId = useId();
  const earlier = useRef<HTMLButtonElement>(null);
  const later = useRef<HTMLButtonElement>(null);
  const focusMatch = useRef<CaptureStep["direction"] | undefined>(undefined);
  const active = useRef(false);
  const pending = useRef(false);
  const cursor = useRef<string | undefined>(undefined);
  const used = useRef(new Set<string>());
  const visited = useRef(new Map<number, string>());
  const serial = useRef(0);
  const { generation, taskId, dispatchId } = target;
  const valid = validCaptureQuery(query);
  const busy = view.kind === "busy";
  const shown = view.kind === "page" ? view : undefined;
  const page = shown?.result;
  const position = shown ? shown.offset + shown.index + 1 : 0;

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
      const mark = node.querySelector("mark[aria-current='true']");
      if (mark) {
        // Scroll the bounded output pane only, leaving the task and buttons in place.
        const box = mark.getBoundingClientRect();
        node.scrollTop += box.top - node.getBoundingClientRect().top - Math.max(0, (node.clientHeight - box.height) / 2);
      } else node.scrollTop = 0;
      const button = focusMatch.current === "older" ? earlier.current : focusMatch.current === "newer" ? later.current : null;
      focusMatch.current = undefined;
      (button && !button.disabled ? button : node).focus({ preventScroll: true });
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
      const offset = captureMatchOffset(result, query, shown?.offset ?? 0, move);
      if (offset === undefined) throw new Error();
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
      const index = !query || direction === "newer" ? 0 : Math.max(0, result.pageMatches - 1);
      setView({ kind: "page", result, offset, index });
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

  function step(direction: CaptureStep["direction"]) {
    if (!active.current || !shown || !query || pending.current || document.hidden || !current()
      || frame.expiresAtMs <= Date.now() || cursor.current !== shown.result.cursor) return;
    const index = shown.index + (direction === "older" ? -1 : 1);
    if (shown.offset + index < 0 || shown.offset + index >= shown.result.matches) return;
    focusMatch.current = direction;
    if (index < 0 || index >= shown.result.pageMatches) void read(direction);
    else setView({ ...shown, index });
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
          aria-describedby={query ? positionId : undefined}
          className="max-h-64 overflow-auto whitespace-pre-wrap break-all font-mono select-text">
          <Matches text={page.text} query={query} index={shown?.index ?? 0} />
        </pre>
        {!!query && <div className="flex flex-wrap items-center gap-2">
          <span id={positionId} role="status" aria-atomic="true" data-testid="fleet-pty-capture-position">
            {t("orchestration.ptyCapturePosition", { current: position, total: page.matches })}
          </span>
          <Button ref={earlier} data-testid="fleet-pty-capture-previous-match" aria-describedby={positionId}
            disabled={position <= 1} onClick={() => step("older")}>
            {t("orchestration.ptyCapturePreviousMatch")}
          </Button>
          <Button ref={later} data-testid="fleet-pty-capture-next-match" aria-describedby={positionId}
            disabled={position >= page.matches} onClick={() => step("newer")}>
            {t("orchestration.ptyCaptureNextMatch")}
          </Button>
        </div>}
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
