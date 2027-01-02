import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  canReanchor, canResolveOutdated, excerpt, sameFile, targetLines, type Line, type Review, type ReviewNote,
} from "../../lib/orchestration/reanchor";
import { ThemedSelect } from "../ThemedSelect";
import { annotationSideKey } from "../../lib/orchestration/diffAnnotation";
import { Button } from "../ui/Button";
import type { useDiffReanchor } from "./useDiffReanchor";

type Actions = ReturnType<typeof useDiffReanchor>;
type Props = {
  review: Review;
  notes: ReviewNote[];
  actions: Actions;
  resolveCurrent: (id: string) => void;
};
const code = "max-h-48 min-h-8 overflow-auto rounded bg-[var(--taomni-bg)] p-2 font-mono text-[var(--taomni-text)]";
const lineId = (n: number) => "L" + n;

function LineChoice({ label, id, lines, value, onChange, disabled }: {
  label: string;
  id: string;
  lines: Line[];
  value: string;
  onChange: (line: string) => void;
  disabled: boolean;
}) {
  const t = useT();
  const options = useMemo(() => [
    { value: "", label: t("orchestration.reanchorPick") },
    ...lines.map((row) => ({ value: String(row.line), label: lineId(row.line) + " · " + row.text })),
  ], [t, lines]);
  if (options.length > 12) return <div className="min-w-0">
    <span>{label}</span>
    <ThemedSelect label={label} className="w-full" testId={id} value={value}
      options={options} disabled={disabled} onChange={onChange} />
  </div>;
  return <label className="block min-w-0">{label}
    <select data-testid={id} className="taomni-input w-full" value={value}
      disabled={disabled} onChange={(event) => onChange(event.target.value)}>
      {options.map((item) => <option key={item.value} value={item.value}>{item.label}</option>)}
    </select>
  </label>;
}

function Card({ note, review, lines, actions, resolveCurrent }: Omit<Props, "notes"> & { note: ReviewNote; lines: Line[] }) {
  const t = useT();
  const editing = actions.editing === note.id;
  const waiting = actions.waiting === note.id;
  const canClose = actions.capable && canResolveOutdated(note, review);
  const existing = !!review.id && note.snapshotId === review.id;
  const allowed = canClose && canReanchor(note, review) && lines.length > 0;
  const opener = useRef<HTMLButtonElement>(null);
  const inputs = useRef<HTMLDivElement>(null);
  const restore = useRef(false);
  const [start, setStart] = useState("");
  const [end, setEnd] = useState("");
  const range = { startLine: Number(start), endLine: Number(end) };
  const proposed = editing && start && end ? excerpt(lines, range) : null;
  const modified = note.side === undefined || note.side === "modified";
  const preview = editing ? proposed : modified && sameFile(note, review) ? excerpt(lines, note) : null;
  const location = note.filePath + " · " + t(annotationSideKey(note.side)) + " · " + lineId(note.startLine) + "–" + lineId(note.endLine);
  const endings = useMemo(() => start ? lines.slice(Number(start) - 1) : [], [lines, start]);

  useLayoutEffect(() => {
    if (editing) inputs.current?.querySelector<HTMLElement>('select,[role="combobox"]')?.focus();
    else {
      setStart("");
      setEnd("");
      if (restore.current) opener.current?.focus();
      restore.current = false;
    }
  }, [editing]);

  function cancel() {
    if (actions.blocked) return;
    restore.current = true;
    actions.cancel();
  }

  return <article data-testid="fleet-diff-annotation-outdated"
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-warning-border)] bg-[var(--taomni-warning-bg)] p-3 text-xs">
    <div className="flex flex-wrap items-center gap-2">
      <span className="font-medium text-[var(--taomni-warning-text)]">{t("orchestration.diffOutdated")}</span>
      <span className="min-w-0 break-all font-mono">{location}</span>
    </div>
    <p className="whitespace-pre-wrap break-words">{note.body}</p>
    <div data-testid="fleet-diff-outdated-compare" className="grid gap-2 [grid-template-columns:repeat(auto-fit,minmax(min(100%,15rem),1fr))]">
      <figure className="min-w-0 space-y-1">
        <figcaption className="break-all">{t("orchestration.diffOutdatedCompare")} · {note.snapshotId}</figcaption>
        <pre className={code} data-testid="fleet-diff-reanchor-old">{note.originalSnippet ?? t("orchestration.reanchorNoOriginal")}</pre>
      </figure>
      <figure className="min-w-0 space-y-1">
        <figcaption className="break-all">{t(editing ? "orchestration.reanchorSelection" : modified ? "orchestration.reanchorParallel" : "orchestration.diffSideComparisonUnavailable")} · {review.path}</figcaption>
        <pre className={code} data-testid="fleet-diff-reanchor-current">{preview ?? t(editing
          ? "orchestration.reanchorChoose" : "orchestration.reanchorNoEquivalent")}</pre>
      </figure>
    </div>
    {editing ? <fieldset className="min-w-0 space-y-2" disabled={actions.blocked} onKeyDown={(event) => {
      if (event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat || event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      cancel();
    }}>
      <legend>{t("orchestration.reanchorInstructions")}</legend>
      <div ref={inputs} className="grid min-w-0 gap-2 sm:grid-cols-2">
        <LineChoice label={t("orchestration.reanchorStart")} id="fleet-diff-reanchor-start"
          lines={lines} value={start} disabled={actions.blocked} onChange={(value) => { setStart(value); setEnd(""); }} />
        <LineChoice label={t("orchestration.reanchorEnd")} id="fleet-diff-reanchor-end"
          lines={endings} value={end} disabled={!start || actions.blocked} onChange={setEnd} />
      </div>
      <p data-testid="fleet-diff-reanchor-range" role="status">{proposed === null ? t("orchestration.reanchorChoose")
        : t("orchestration.reanchorRange", { start, end })}</p>
      <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-diff-reanchor-cancel" onClick={cancel}>{t("orchestration.reanchorCancel")}</Button>
        <Button data-testid="fleet-diff-reanchor-save" busy={waiting} disabled={proposed === null || actions.blocked}
          onClick={() => { if (proposed !== null) void actions.submit(note, range); }}>{t("orchestration.reanchorSave")}</Button>
      </div>
    </fieldset> : <>
      {!allowed && <p>{t("orchestration.reanchorUnavailable")}</p>}
      <div className="flex flex-wrap gap-2">
        {allowed && <Button data-testid="fleet-diff-reanchor-open" ref={opener}
          aria-label={t("orchestration.reanchorOpen") + " · " + location}
          disabled={!!actions.editing || actions.blocked} onClick={() => actions.open(note)}>
          {t("orchestration.reanchorOpen")}
        </Button>}
        {(existing || canClose) && <Button data-testid="fleet-diff-resolve-note"
          aria-label={t("orchestration.diffResolve") + " · " + location}
          busy={waiting} disabled={!!actions.editing || actions.blocked}
          onClick={() => existing ? resolveCurrent(note.id) : void actions.submit(note)}>{t("orchestration.diffResolve")}</Button>}
      </div>
    </>}
  </article>;
}

export function FleetOutdatedReview({ notes, actions, review, resolveCurrent }: Props) {
  const t = useT();
  const lines = useMemo(() => notes.length && actions.visible ? targetLines(review) : [], [notes.length, actions.visible, review]);
  if (!actions.visible) return null;
  const visible = notes.filter((note) => actions.capable || note.revision === undefined);
  if (!visible.length && !actions.outcome) return null;
  return <div className="space-y-2 px-3 pb-3">
    {visible.map((note) => <Card key={note.id} note={note} review={review} actions={actions}
      lines={lines} resolveCurrent={resolveCurrent} />)}
    {actions.outcome && <p ref={actions.status} tabIndex={-1} data-testid="fleet-diff-reanchor-status"
      role={actions.outcome === "unknown" ? "alert" : "status"} className="text-xs">
      {t(actions.outcome === "unknown" ? "orchestration.reanchorUnknown"
        : actions.outcome === "saved" ? "orchestration.reanchorSaved" : "orchestration.reanchorResolved")}
    </p>}
  </div>;
}
