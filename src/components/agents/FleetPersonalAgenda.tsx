import { useLocale, useT } from "../../lib/i18n";
import { agendaDays, type AgendaDays, type AgendaPage } from "../../lib/orchestration/personalAgenda";

export function agendaTime(locale: string, ms: number) {
  return new Intl.DateTimeFormat(locale, { year: "numeric", month: "short", day: "numeric",
    hour: "2-digit", minute: "2-digit", second: "2-digit", timeZoneName: "shortOffset" }).format(ms);
}

export function AgendaRange({ value, disabled, change }: {
  value: AgendaDays;
  disabled: boolean;
  change: (days: AgendaDays) => void;
}) {
  const t = useT();
  return <>
    <label className="block">{t("orchestration.personalRange")}
      <select value={value} disabled={disabled} className="taomni-input w-full" data-testid="fleet-personal-range"
        onChange={(event) => {
          const selected = agendaDays.find((d) => String(d) === event.target.value);
          if (selected) change(selected);
        }}>
        {agendaDays.map((days) => <option key={days} value={days}>
          {t("orchestration.personalDuration", { hours: days * 24 })}
        </option>)}
      </select>
    </label>
    <p>{t("orchestration.personalAgendaHint")}</p>
  </>;
}

export function AgendaResults({ page }: { page: AgendaPage }) {
  const t = useT();
  const { locale } = useLocale();
  return <section className="space-y-2 select-text break-words" aria-live="polite" data-testid="fleet-personal-agenda">
    <p className="font-medium">{t("orchestration.personalAgenda")}</p>
    <p>{agendaTime(locale, page.range.fromMs)} – {agendaTime(locale, page.range.untilMs)}</p>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.personalAgendaSync", {
      time: agendaTime(locale, page.lastSyncMs),
    })}</p>
    {page.items.length === 0 ? <p>{t("orchestration.personalAgendaEmpty")}</p> :
      <ol className="space-y-2">
        {page.items.map(({ title, startMs }, index) => <li key={index}
          className="space-y-1 rounded border border-[var(--taomni-card-border)] px-3 py-2">
          <time className="tabular-nums" dateTime={new Date(startMs).toISOString()}>{agendaTime(locale, startMs)}</time>
          <p className="break-all"><bdi>{title}</bdi></p>
        </li>)}
      </ol>}
    {page.limited && <p>{t("orchestration.personalLimited")}</p>}
    <p>{t("orchestration.personalTemporary")}</p>
  </section>;
}
