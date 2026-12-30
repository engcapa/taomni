import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  attachmentFolder, inspectAttachments, listAttachments, previewAttachments,
  type AttachmentChoice, type AttachmentList, type AttachmentOffer, type AttachmentRow, type Mailbox,
} from "../../lib/orchestration/mailAttachments";
import { checkPersonal, clearPersonal } from "../../lib/orchestration/personalMail";
import { Button } from "../ui/Button";

interface Props {
  source: Mailbox;
  initialFolder: string;
  current: () => boolean;
  again: () => void;
}

type Notice = "failed" | "cancelled" | "expired";
type View = { step: "folder" }
  | { step: "select"; list: AttachmentList; offer: AttachmentOffer }
  | { step: "results"; rows: AttachmentRow[] }
  | { step: "retired"; notice: Notice };

const kind = {
  pdf: "PDF", text: "TXT", png: "PNG", jpeg: "JPEG", docx: "DOCX", xlsx: "XLSX", pptx: "PPTX",
} as const;

export function FleetMailAttachments({ source, initialFolder, current, again }: Props) {
  const { account, accounts, binding } = source;
  const t = useT();
  const [view, setView] = useState<View>({ step: "folder" });
  const [folder, setFolder] = useState(() => attachmentFolder(initialFolder) ? initialFolder : "");
  const [selected, setSelected] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState(false);
  const mounted = useRef(false);
  const retired = useRef(false);
  const active = useRef(false);
  const deadline = useRef(accounts.expiresAtMs);
  const timer = useRef<number | undefined>(undefined);
  const question = useRef<AbortController | undefined>(undefined);
  const checking = useRef<Promise<void> | undefined>(undefined);
  const directory = useRef<HTMLInputElement>(null);
  const first = useRef<HTMLInputElement>(null);
  const retry = useRef<HTMLButtonElement>(null);
  const hint = useId();
  const page = view.step === "select" ? view.list.page : undefined;
  const choices = page?.items.filter((row) => selected.includes(row.messageRef)) ?? [];
  const valid = attachmentFolder(folder);
  const canReview = view.step === "folder" ? valid && !editing : view.step === "select" && choices.length > 0;
  const reset = view.step === "results" || view.step === "retired" || page?.items.length === 0;
  const own = () => mounted.current && current() && !retired.current && !document.hidden;

  function describe(row: AttachmentChoice) {
    return t("orchestration.partIdentity", {
      position: row.position, time: new Date(row.sentAtMs).toISOString().replace(".000Z", "Z"),
      count: row.attachmentCount,
    });
  }

  function retire(notice: Notice) {
    if (!mounted.current || retired.current) return;
    retired.current = true;
    question.current?.abort();
    window.clearTimeout(timer.current);
    void clearPersonal(binding).catch(() => undefined);
    setBusy(false);
    setSelected([]);
    setFolder("");
    setView({ step: "retired", notice });
  }

  function arm(expires: number) {
    deadline.current = expires;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => retire("expired"), Math.max(0, expires - Date.now()));
  }

  useLayoutEffect(() => {
    mounted.current = true;
    arm(accounts.expiresAtMs);
    const hide = () => { if (document.hidden) retire("expired"); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      mounted.current = false;
      question.current?.abort();
      window.clearTimeout(timer.current);
      document.removeEventListener("visibilitychange", hide);
    };
  }, [accounts.expiresAtMs]);

  useLayoutEffect(() => {
    if (busy) return;
    const element = reset ? retry.current : view.step === "folder" ? directory.current : first.current;
    element?.focus({ preventScroll: true });
  }, [busy, reset, view.step]);

  useEffect(() => {
    if (view.step === "retired") return;
    // Check the original grant and host only. This does not refresh the
    // header snapshot or request attachment metadata a second time.
    const interval = window.setInterval(() => {
      if (!own() || checking.current || active.current) return;
      checking.current = checkPersonal(binding).catch(() => retire("failed"))
        .finally(() => { checking.current = undefined; });
    }, 2000);
    return () => window.clearInterval(interval);
  }, [binding, view.step]);

  async function decide() {
    if (!own() || !canReview || active.current || Date.now() >= deadline.current) return;
    active.current = true;
    setBusy(true);
    const controller = new AbortController();
    question.current = controller;
    const live = () => own() && !controller.signal.aborted && Date.now() < deadline.current;
    try {
      await checking.current;
      if (!live()) return;
      if (view.step === "folder") {
        const offer = await previewAttachments(source, folder);
        if (!live()) return;
        arm(offer.expiresAtMs);
        const yes = await confirmAppDialog({
          signal: controller.signal,
          title: t("orchestration.partTitle"),
          confirmLabel: t("orchestration.partHeaders"),
          message: t("orchestration.partExplain", { name: offer.name, version: offer.version, folder: offer.folder }),
        });
        if (!live()) return;
        if (!yes) return retire("cancelled");
        const list = await listAttachments(source, offer);
        if (!live()) return;
        await checkPersonal(binding);
        if (live()) setView({ step: "select", list, offer });
      } else if (view.step === "select") {
        const yes = await confirmAppDialog({
          signal: controller.signal,
          title: t("orchestration.partTitle"),
          confirmLabel: t("orchestration.partInspect"),
          danger: true,
          message: t("orchestration.partConfirm", { name: account.name, version: accounts.version,
            folder: view.offer.folder, choices: choices.map(describe).join("\n") }),
        });
        if (!live()) return;
        if (!yes) return retire("cancelled");
        const rows = await inspectAttachments(source, view.offer, view.list, choices);
        if (!live()) return;
        await checkPersonal(binding);
        if (!live()) return;
        setSelected([]);
        setView({ step: "results", rows });
      }
    } catch {
      retire("failed");
    } finally {
      active.current = false;
      if (question.current === controller) question.current = undefined;
      if (mounted.current) setBusy(false);
    }
  }

  function key(event: KeyboardEvent<HTMLInputElement>) {
    if (event.key !== "Enter" || editing || event.repeat || event.nativeEvent.isComposing
      || event.nativeEvent.keyCode === 229 || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    event.stopPropagation();
    void decide();
  }

  return <section data-testid="fleet-mail-part-panel" className="space-y-3 break-words" aria-busy={busy}>
    <h3 className="font-medium">{t("orchestration.partTitle")}</h3>
    {view.step !== "retired" && <>
      <p className="break-all">{t("orchestration.partAccount", { name: account.name, version: accounts.version })}</p>
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.partScope")}</p>
    </>}
    {view.step === "folder" && <>
      <label className="block">{t("orchestration.personalFolder")}
        <input ref={directory} data-testid="fleet-mail-part-folder" className="taomni-input w-full"
          aria-invalid={!valid && !editing} aria-describedby={hint} value={folder} disabled={busy}
          autoComplete="off" spellCheck={false} onKeyDown={key}
          onCompositionStart={() => setEditing(true)} onCompositionEnd={() => setEditing(false)}
          onChange={(e) => setFolder(e.target.value)} />
      </label>
      <p id={hint} role={!valid && !editing ? "alert" : undefined} data-testid="fleet-mail-part-hint"
        className={valid || editing ? "text-[var(--taomni-text-muted)]" : "text-[var(--taomni-danger)]"}>
        {t(valid || editing ? "orchestration.partFolder" : "orchestration.partInvalid")}
      </p>
    </>}
    {page && <fieldset className="min-w-0 space-y-2" disabled={busy}>
      <legend data-testid="fleet-mail-part-selection">
        {t("orchestration.partSelected", { folder, count: choices.length, total: page.items.length })}
      </legend>
      {page.limited && <p data-testid="fleet-mail-part-limit">{t("orchestration.partLimit")}</p>}
      {page.items.length ? page.items.map((row, n) => <label key={row.messageRef}
        className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" ref={n === 0 ? first : undefined}
          data-testid={"fleet-mail-part-item-" + (n + 1)} checked={selected.includes(row.messageRef)}
          onChange={(event) => setSelected(event.target.checked
            ? [...selected, row.messageRef] : selected.filter((id) => id !== row.messageRef))} />
        <span>{describe(row)}</span>
      </label>) : <p role="status" data-testid="fleet-mail-part-empty">{t("orchestration.partEmpty")}</p>}
    </fieldset>}
    {view.step === "results" && <section role="status" data-testid="fleet-mail-part-results" className="space-y-2 select-text">
      <h4 className="font-medium">{t("orchestration.partReport", { folder, count: view.rows.length })}</h4>
      {view.rows.map((row) => <div key={row.choice.messageRef} className="rounded border border-[var(--taomni-card-border)] p-2">
        <p>{describe(row.choice)}</p>
        <ol>{row.parts.map((part) => <li key={part.position}>
          {t("orchestration.partRow", { index: part.position, kind: kind[part.kind], bytes: part.bytes })}
        </li>)}</ol>
      </div>)}
      <p>{t("orchestration.partSnapshot")}</p>
    </section>}
    {busy && <p role="status" data-testid="fleet-mail-part-working">{t("orchestration.partWorking")}</p>}
    {view.step === "retired" && <p role="alert" data-testid="fleet-mail-part-status">
      {t(view.notice === "failed" ? "orchestration.partFailed"
        : view.notice === "expired" ? "orchestration.personalExpired" : "orchestration.partCancelled")}
    </p>}
    <div className="flex flex-wrap gap-2">
      {!reset && <Button data-testid="fleet-mail-part-cancel" onClick={() => retire("cancelled")}>
        {t("orchestration.partCancel")}
      </Button>}
      {reset ? <Button ref={retry} data-testid="fleet-mail-part-again" variant="primary" onClick={again}>
        {t("orchestration.personalAgain")}
      </Button> : <Button data-testid="fleet-mail-part-review" variant="primary" disabled={!canReview || busy}
        busy={busy} onClick={() => void decide()}>
        {t(page ? "orchestration.partReview" : "orchestration.partPreview")}
      </Button>}
    </div>
  </section>;
}
