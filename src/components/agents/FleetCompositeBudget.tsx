import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { fields } from "../../lib/orchestration/workerOperation";
import { Button } from "../ui/Button";

type Page = { runId: string; scopes: string[]; more: boolean };
type Props = { runId: string; selected: string; onSelect: (key: string) => void; owned: () => boolean };

// SQLite's BINARY comparison on this UTF-8 database differs from JS
// string ordering for supplementary characters.
function later(previous: string, next: string) {
  const encoder = new TextEncoder();
  const a = encoder.encode(previous);
  const b = encoder.encode(next);
  for (let i = 0; i < Math.min(a.length, b.length); i++) {
    if (a[i] !== b[i]) return a[i] < b[i];
  }
  return a.length < b.length;
}

function matchesPage(page: Page | undefined, runId: string, after: string) {
  if (!page || !fields(page, 3) || page.runId !== runId || typeof page.more !== "boolean"
    || !Array.isArray(page.scopes) || page.scopes.length > 10 || (page.more && page.scopes.length !== 10)) return false;
  let prior = after;
  for (const key of page.scopes) {
    if (typeof key !== "string" || /[\p{Cc}\p{Cs}\p{Bidi_Control}]/u.test(key)) return false;
    const match = /^acct:[^|]+\|src:[^|]+\|env:[^|]+\|run:([^|]+)\|reset:(\d+|none|\*)$/.exec(key);
    if (!match || (match[1] !== runId && match[1] !== "*") || !later(prior, key)) return false;
    if (match[2] !== "*" && match[2] !== "none"
      && (match[2].length > 19 || BigInt(match[2]) > 9_223_372_036_854_775_807n)) return false;
    prior = key;
  }
  return true;
}

export function FleetCompositeBudget({ runId, selected, onSelect, owned }: Props) {
  const t = useT();
  const [cursors, setCursors] = useState<string[]>([""]);
  const [page, setPage] = useState<Page | null>();
  const version = useRef(0);
  const current = version.current;
  const after = cursors[cursors.length - 1];
  useEffect(() => {
    if (!owned()) return;
    let live = true;
    const requestId = "composite-" + crypto.randomUUID();
    const valid = () => live && current === version.current && owned();
    void orchestrationRequest<Page>("budget.status", { compositeForRun: runId, ...(after ? { after } : {}) }, requestId)
      .then(({ ok, result, requestId: reply }) => {
        if (valid()) setPage(ok && reply === requestId && matchesPage(result, runId, after) ? result : null);
      }).catch(() => { if (valid()) setPage(null); });
    return () => { live = false; };
  }, [runId, after, cursors, current, owned]);
  const navigate = (destination: string[]) => {
    if (!owned() || current !== version.current) return;
    version.current++;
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
        disabled={!page.scopes.length} onChange={(e) => {
          const next = e.target.value;
          if (owned() && current === version.current && (!next || page.scopes.includes(next))) onSelect(next);
        }}>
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
