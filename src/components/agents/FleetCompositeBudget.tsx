import { useEffect, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { Button } from "../ui/Button";

type Page = { runId: string; scopes: string[]; more: boolean };
type Props = { runId: string; selected: string; onSelect: (key: string) => void };

function matchesPage(page: Page | undefined, runId: string, after: string) {
  return page?.runId === runId && typeof page.more === "boolean"
    && Array.isArray(page.scopes) && page.scopes.length <= 10 && (!page.more || page.scopes.length === 10)
    && new Set(page.scopes).size === page.scopes.length
    && page.scopes.every((key) => typeof key === "string" && key !== after
      && /^acct:[^|]+\|src:[^|]+\|env:[^|]+\|run:[^|]+\|reset:(?:\d+|none|\*)$/.test(key)
      && [runId, "*"].includes(key.split("|")[3].slice(4)));
}

export function FleetCompositeBudget({ runId, selected, onSelect }: Props) {
  const t = useT();
  const [cursors, setCursors] = useState<string[]>([""]);
  const [page, setPage] = useState<Page | null>();
  const after = cursors[cursors.length - 1];
  useEffect(() => {
    let live = true;
    void orchestrationRequest<Page>("budget.status", { compositeForRun: runId, ...(after ? { after } : {}) })
      .then(({ ok, result }) => {
        if (live) setPage(ok && matchesPage(result, runId, after) ? result : null);
      }).catch(() => { if (live) setPage(null); });
    return () => { live = false; };
  }, [runId, after, cursors]);
  const navigate = (destination: string[]) => {
    onSelect("");
    setPage(undefined);
    setCursors(destination);
  };
  return <div className="space-y-2">
    <p>{t("orchestration.compositeInherit")}</p>
    {page === undefined && <p role="status">{t("orchestration.compositeLoading")}</p>}
    {page === null && <>
      <p role="alert">{t("orchestration.compositeFailed")}</p>
      <Button data-testid="fleet-composite-retry" onClick={() => navigate([...cursors])}>{t("orchestration.actionRetry")}</Button>
    </>}
    {page && <label className="block">{t("orchestration.compositePolicy")}
      <select className="taomni-input w-full" data-testid="fleet-composite-policy" value={selected}
        disabled={!page.scopes.length} onChange={(e) => onSelect(e.target.value)}>
        <option value="">{t(page.scopes.length ? "orchestration.compositeChoose" : "orchestration.compositeEmpty")}</option>
        {page.scopes.map((key) => <option key={key} value={key}>{key}</option>)}
      </select>
    </label>}
    {selected && <p className="break-all" data-testid="fleet-composite-selected">{selected}</p>}
    <div className="flex gap-2">
      <Button data-testid="fleet-composite-prev" disabled={page === undefined || !after}
        onClick={() => navigate(cursors.slice(0, -1))}>{t("orchestration.compositePrev")}</Button>
      <Button data-testid="fleet-composite-next" disabled={!page?.more}
        onClick={() => { if (page?.more) navigate([...cursors, page.scopes[page.scopes.length - 1]]); }}>
        {t("orchestration.compositeNext")}
      </Button>
    </div>
  </div>;
}
