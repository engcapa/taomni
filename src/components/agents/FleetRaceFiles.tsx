import { useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { RaceFile } from "../../lib/orchestration/raceFiles";
import type { RaceCandidate } from "../../lib/orchestration/raceCandidate";
import { FleetRaceCandidate, type CommitAccess } from "./FleetRaceCandidate";
import { Button } from "../ui/Button";

type Props = {
  current: () => boolean;
  inspect: () => Promise<RaceFile[]>;
  preview?: (files: RaceFile[]) => Promise<RaceCandidate>;
  commit?: CommitAccess;
};

// Keep source text only in this view. Rechecking either comparison removes
// the whole view, including queued callbacks from the previous read.
export function FleetRaceFiles({ current, inspect, preview, commit }: Props) {
  const t = useT();
  const help = useId();
  const [view, setView] = useState<"pending" | "failed" | RaceFile[]>();
  const pending = useRef<number | undefined>(undefined);
  const restore = useRef<HTMLButtonElement | null>(null);
  const sequence = useRef(0);
  const expires = useRef(0);

  function forget() {
    sequence.current++;
    expires.current = 0;
    window.clearTimeout(pending.current);
    pending.current = undefined;
    restore.current = null;
  }

  useLayoutEffect(() => {
    function hide() {
      forget();
      setView(undefined);
    }
    function visibility() {
      if (document.hidden) hide();
    }
    document.addEventListener("visibilitychange", visibility);
    window.addEventListener("pagehide", hide);
    return () => {
      document.removeEventListener("visibilitychange", visibility);
      window.removeEventListener("pagehide", hide);
      forget();
    };
  }, []);
  useLayoutEffect(() => {
    if (!view || view === "pending") return;
    const button = restore.current;
    restore.current = null;
    if (button?.isConnected && document.activeElement === document.body) button.focus({ preventScroll: true });
  }, [view]);

  const open = Array.isArray(view);
  const tokenAtRender = sequence.current;
  function toggle(button: HTMLButtonElement) {
    if (open) {
      forget();
      setView(undefined);
      return;
    }
    if (document.hidden || !current() || pending.current !== undefined) return;
    const token = ++sequence.current;
    const finish = (files?: RaceFile[]) => {
      if (sequence.current !== token || !current() || document.hidden) return;
      sequence.current++;
      window.clearTimeout(pending.current);
      pending.current = undefined;
      expires.current = files ? Date.now() + 60_000 : 0;
      setView(files ?? "failed");
      if (files) pending.current = window.setTimeout(() => {
        forget();
        setView(undefined);
      }, 60_000);
    };
    restore.current = document.activeElement === button ? button : null;
    pending.current = window.setTimeout(() => finish(), 15_000);
    setView("pending");
    void inspect().then(finish, () => finish());
  }
  const side = (title: string, text: string | null) => <div className="min-w-0">
    <p className="text-[var(--taomni-text-muted)]">{title}</p>
    {text === null ? <p>{t("orchestration.raceFileAbsent")}</p>
      : !text ? <p>{t("orchestration.raceFileEmpty")}</p>
        : <pre dir="ltr" tabIndex={0} aria-label={title}
          className="taomni-mono max-h-56 select-text overflow-auto whitespace-pre-wrap break-all rounded border border-[var(--border)] p-2">{text}</pre>}
  </div>;
  return <div className="min-w-0 space-y-1">
    <p id={help} className="text-[var(--taomni-text-muted)]">{t("orchestration.raceFilesHelp")}</p>
    <Button data-testid="fleet-race-files-toggle" aria-describedby={help} aria-expanded={open}
      busy={view === "pending"} onClick={(event) => toggle(event.currentTarget)}>
      {t(open ? "orchestration.raceFilesHide" : "orchestration.raceFilesShow")}
    </Button>
    {view === "failed" && <p role="alert">{t("orchestration.raceFilesFailed")}</p>}
    {open && <div data-testid="fleet-race-files" className="min-w-0 space-y-2">
      <p role="status">{t("orchestration.raceFilesShown", { count: view.length })}</p>
      {view.map((row) => <section key={row.path} className="min-w-0 space-y-1">
        <p className="taomni-mono break-all">{row.path}</p>
        {side(t("orchestration.raceFileBefore"), row.before)}
        {side(t("orchestration.raceFileAfter"), row.after)}
      </section>)}
      {preview && <FleetRaceCandidate commit={commit} preview={() => preview(view)}
        current={() => tokenAtRender === sequence.current && Date.now() < expires.current && current() && !document.hidden} />}
    </div>}
  </div>;
}
