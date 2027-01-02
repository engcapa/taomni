import { useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { RaceCandidate } from "../../lib/orchestration/raceCandidate";
import { Button } from "../ui/Button";

type Props = {
  current: () => boolean;
  preview: () => Promise<RaceCandidate>;
};

export function FleetRaceCandidate({ current, preview }: Props) {
  const t = useT();
  const help = useId();
  const [result, setResult] = useState<RaceCandidate | "pending" | "failed">();
  const active = useRef<number | undefined>(undefined);
  const restore = useRef<HTMLButtonElement | null>(null);
  useLayoutEffect(() => () => {
    window.clearTimeout(active.current);
    active.current = undefined;
    restore.current = null;
  }, []);
  useLayoutEffect(() => {
    if (!result || result === "pending") return;
    const button = restore.current;
    restore.current = null;
    if (button?.isConnected && document.activeElement === document.body) button.focus({ preventScroll: true });
  }, [result]);

  function open(button: HTMLButtonElement) {
    if (active.current !== undefined || !current() || document.hidden) return;
    const finish = (value?: RaceCandidate) => {
      if (active.current !== timer || !current() || document.hidden) return;
      window.clearTimeout(timer);
      active.current = undefined;
      setResult(value ?? "failed");
    };
    const timer = window.setTimeout(() => finish(), 15_000);
    active.current = timer;
    restore.current = document.activeElement === button ? button : null;
    setResult("pending");
    void preview().then(finish, () => finish());
  }
  return <div className="min-w-0 space-y-1">
    <p id={help} className="text-[var(--taomni-text-muted)]">{t("orchestration.raceDraftHelp")}</p>
    <Button data-testid="fleet-race-draft-check" aria-describedby={help} busy={result === "pending"}
      onClick={(event) => open(event.currentTarget)}>{t("orchestration.raceDraftCheck")}</Button>
    {result === "failed" && <p role="alert">{t("orchestration.raceDraftFailed")}</p>}
    {typeof result === "object" && <div data-testid="fleet-race-draft" className="space-y-1">
      <p role="status">{t("orchestration.raceDraftStatus")}</p>
      <dl className="grid min-w-0 grid-cols-1 gap-1">
        {[
          [t("orchestration.raceDraftParent"), result.parent],
          [t("orchestration.raceDraftTree"), result.tree],
          [t("orchestration.raceDraftObject"), result.object],
          [t("orchestration.raceDraftRef"), result.reference],
          [t("orchestration.raceDraftIdentity"), result.author],
          [t("orchestration.raceDraftDate"), new Date(result.timestamp * 1000).toISOString()],
          [t("orchestration.raceDraftMessage"), result.subject],
        ].map(([title, value]) => <div key={title}>
          <dt className="text-[var(--taomni-text-muted)]">{title}</dt>
          <dd className="taomni-mono select-text break-all" dir="ltr">{value}</dd>
        </div>)}
      </dl>
    </div>}
  </div>;
}
