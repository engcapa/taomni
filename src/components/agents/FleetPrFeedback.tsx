import { useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import type { PrPage } from "../../lib/orchestration/prChecks";
import { feedbackCount, type FeedbackKind, type FeedbackPage } from "../../lib/orchestration/prFeedback";
import { readFeedback, type PrReview } from "../../lib/orchestration/prRefresh";
import { Button } from "../ui/Button";

interface Props {
  view: PrReview;
  page: PrPage;
  onInvalid: () => void;
  current: () => boolean;
}

const categories = { reviews: "feedbackReviews", discussion: "feedbackDiscussion", inline: "feedbackInline" };
const relations = { discussion: "feedbackWhole", current: "feedbackCurrent", previous: "feedbackPrevious", unlinked: "feedbackUnlinked" };
const states = {
  approved: "feedbackApproved", changesRequested: "feedbackChanges", commented: "feedbackCommented",
  dismissed: "feedbackDismissed", other: "feedbackUnknown",
};
const hidden = {
  inactive: "feedbackInactive", empty: "feedbackEmpty", unrelated: "feedbackUnrelated",
  withheld: "feedbackWithheld", long: "feedbackLong",
};

export function FleetPrFeedback({ view, page, current, onInvalid }: Props) {
  const t = useT();
  const [selection, setSelection] = useState<FeedbackPage>();
  const [busy, setBusy] = useState(false);
  const mounted = useRef(false);
  const pending = useRef(false);
  const returnTo = useRef<HTMLButtonElement | null>(null);
  const next = useRef<HTMLButtonElement>(null);
  const shouldFocus = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  useLayoutEffect(() => {
    if (busy || !selection || !shouldFocus.current) return;
    shouldFocus.current = false;
    if (document.activeElement === document.body || !document.activeElement) {
      (next.current ?? returnTo.current)?.focus();
    }
  }, [selection, busy]);

  async function show(kind: FeedbackKind, button?: HTMLButtonElement) {
    if (pending.current || !current()) return;
    const cursor = button ? undefined : selection;
    if (button) returnTo.current = button;
    pending.current = true;
    setSelection(undefined);
    setBusy(true);
    try {
      const result = await readFeedback(view, page, kind, cursor);
      if (mounted.current && current()) {
        shouldFocus.current = true;
        setSelection(result);
      }
    } catch {
      if (mounted.current && current()) onInvalid();
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  }
  const report = page.report;
  if (!report || view.status !== "reviewFeedback") return null;
  const label = (kind: FeedbackKind) => t("orchestration." + categories[kind], { count: feedbackCount(report, kind) });
  return <section data-testid="fleet-pr-feedback" aria-label={t("orchestration.feedbackTitle")} className="space-y-2">
    <p>{t("orchestration.feedbackCaution")}</p>
    <div className="flex flex-wrap gap-2" role="group" aria-label={t("orchestration.feedbackTitle")}>
      <Button disabled={busy} data-testid="fleet-pr-reviews-open" aria-pressed={selection?.category === "reviews"}
        onClick={(e) => void show("reviews", e.currentTarget)}>{label("reviews")}</Button>
      <Button disabled={busy} data-testid="fleet-pr-discussion-open" aria-pressed={selection?.category === "discussion"}
        onClick={(e) => void show("discussion", e.currentTarget)}>{label("discussion")}</Button>
      <Button disabled={busy} data-testid="fleet-pr-inline-open" aria-pressed={selection?.category === "inline"}
        onClick={(e) => void show("inline", e.currentTarget)}>{label("inline")}</Button>
    </div>
    {busy && <p role="status">{t("orchestration.checksRemoteChecking")}</p>}
    {selection && <div className="space-y-2">
      <p data-testid="fleet-pr-feedback-range" role="status">
        {label(selection.category)} · {selection.total === 0 ? t("orchestration.feedbackNone")
          : t("orchestration.feedbackRange", {
            start: selection.offset + 1, end: selection.offset + selection.rows.length, total: selection.total,
          })}
      </p>
      <ol data-testid="fleet-pr-feedback-list" className="space-y-2">
        {selection.rows.map((item) => <li key={item.id} className="space-y-1 border-t border-[var(--taomni-card-border)] pt-2">
          <p className="break-words">
            <strong>{t("orchestration." + relations[item.relation])}</strong>
            {item.review && " · " + t("orchestration." + states[item.review])} · #{item.id}
            {item.atMs !== null && <> · <time dateTime={new Date(item.atMs).toISOString()}>
              {new Date(item.atMs).toLocaleString(getLocale())}
            </time></>}
          </p>
          {item.visibility === "shown"
            ? <p dir="auto" className="whitespace-pre-wrap break-all select-text">{item.text}</p>
            : <p className="text-[var(--taomni-text-muted)]">{t("orchestration." + hidden[item.visibility])}</p>}
        </li>)}
      </ol>
      {selection.next !== null && <Button ref={next} data-testid="fleet-pr-feedback-next"
        onClick={() => void show(selection.category)}>{t("orchestration.feedbackNext")}</Button>}
    </div>}
  </section>;
}
