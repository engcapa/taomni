import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import {
  applyDraft, dismissDraft, draftAddress, draftStatus, draftSubject, draftText, reviewDraft, type DraftOutcome, type PlainDraft,
} from "../../lib/orchestration/personalDraft";
import { clearPersonal, type AccountList, type LocalAccount, type MailBinding } from "../../lib/orchestration/personalMail";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

interface Props {
  binding: MailBinding;
  accounts: AccountList;
  account: LocalAccount;
  current: () => boolean;
  close: () => void;
  again: () => void;
  opener?: HTMLElement;
}

const outcomes = {
  saved: "draftSaved", matched: "draftMatched", missing: "draftMissing", changed: "draftChanged",
  unknown: "draftUnknown", unavailable: "draftUnavailable",
} as const;
const blank: PlainDraft = { mode: "save", to: "", subject: "", text: "" };
type Busy = "draftLoading" | "draftBusy" | "draftSaving" | "draftInspecting";
const encoder = new TextEncoder();

export function FleetPersonalDraft({ binding, accounts, account, current, close, again, opener }: Props) {
  const { locale } = useLocale();
  const t = useT();
  const uid = useId();
  const [busy, setBusy] = useState<Busy | undefined>("draftLoading");
  const [result, setResult] = useState<DraftOutcome | "unavailable" | "unknown">();
  const [pending, setPending] = useState<boolean>();
  const [data, setData] = useState<PlainDraft>(blank);
  const [declined, setDeclined] = useState(false);
  const [validate, setValidate] = useState(false);
  const active = useRef(false);
  const working = useRef(false);
  const quitting = useRef(false);
  const dialog = useRef<AbortController | undefined>(undefined);
  const expiry = useRef<number | undefined>(undefined);
  const address = useRef<HTMLInputElement>(null);
  const subject = useRef<HTMLInputElement>(null);
  const text = useRef<HTMLTextAreaElement>(null);
  const confirm = useRef<HTMLButtonElement>(null);
  const retry = useRef<HTMLButtonElement>(null);
  const own = () => active.current && current();
  const dirty = !!(data.to || data.subject || data.text);
  const writing = busy === "draftSaving";
  const invalidTo = !draftAddress(data.to);
  const invalidSubject = !draftSubject(data.subject);
  const invalidText = !draftText(data.text);
  const invalid = invalidTo || invalidSubject || invalidText;
  const time = (value: number) => new Date(value).toLocaleString(locale);

  function finish(status: NonNullable<typeof result>) {
    if (!own()) return;
    active.current = false;
    window.clearTimeout(expiry.current);
    dialog.current?.abort();
    void clearPersonal(binding).catch(() => {});
    setData(blank);
    setPending(undefined);
    setDeclined(false);
    setValidate(false);
    setBusy(undefined);
    setResult(status);
  }

  useLayoutEffect(() => {
    let alive = true;
    active.current = true;
    queueMicrotask(() => {
      if (!alive || !own()) return;
      void draftStatus(binding, accounts, account.accountRef).then((value) => {
        if (alive && own()) {
          setPending(value);
          setBusy(undefined);
        }
      }).catch(() => { if (alive) finish("unavailable"); });
    });
    return () => {
      alive = false;
      active.current = false;
      window.clearTimeout(expiry.current);
      dialog.current?.abort();
    };
  }, [binding, accounts, account]);

  useLayoutEffect(() => {
    if (busy) return;
    if (result) retry.current?.focus();
    else if (declined || pending) confirm.current?.focus();
    else address.current?.focus();
  }, [busy, pending, result]);

  async function leave() {
    if (quitting.current || dialog.current) return;
    if (writing) return finish("unknown");
    if (busy === "draftInspecting") return finish("unavailable");
    if (result || !dirty) return close();
    if (!own()) return;
    quitting.current = true;
    const controller = new AbortController();
    dialog.current = controller;
    const discard = await confirmAppDialog({
      title: t("orchestration.draftDiscardTitle"), message: t("orchestration.draftDiscardBody"),
      confirmLabel: t("orchestration.draftDiscard"), danger: true, signal: controller.signal,
    });
    dialog.current = undefined;
    quitting.current = false;
    if (!own() || controller.signal.aborted) return;
    if (discard) close();
    else text.current?.focus();
  }

  function change(key: "to" | "subject" | "text", value: string) {
    if (busy || working.current) return;
    setData((old) => ({ ...old, [key]: value }));
    setDeclined(false);
  }

  async function submit() {
    if (!own() || working.current || quitting.current || busy || pending === undefined) return;
    if (!pending && invalid) {
      setValidate(true);
      (invalidTo ? address : invalidSubject ? subject : text).current?.focus();
      return;
    }
    working.current = true;
    setDeclined(false);
    setBusy("draftBusy");
    let submitted = false;
    try {
      const plan = await reviewDraft(binding, accounts, account.accountRef, pending ? { mode: "inspect" } : data);
      if (!own()) return;
      // A discard confirmation can begin while the preview is travelling.
      // Retire the preview before returning to editing in that case.
      const controller = new AbortController();
      const overlapping = quitting.current;
      if (!overlapping) dialog.current = controller;
      const draft = plan.draft;
      expiry.current = window.setTimeout(() => controller.abort(), Math.max(0, plan.expiresAtMs - Date.now()));
      const confirmed = !overlapping && await confirmAppDialog({
        title: t(pending ? "orchestration.draftCheck" : "orchestration.draftReview"),
        message: draft.mode === "save" ? t("orchestration.draftQuestion", {
          name: plan.name, version: plan.version, to: draft.to, subject: draft.subject, text: draft.text,
        }) : t("orchestration.draftCheckQuestion", {
          name: plan.name, version: plan.version, time: time(draft.startedAtMs),
        }),
        confirmLabel: t(pending ? "orchestration.draftCheckConfirm" : "orchestration.draftSave"),
        danger: true, signal: controller.signal,
      });
      window.clearTimeout(expiry.current);
      if (!overlapping) dialog.current = undefined;
      if (!own()) return;
      if (controller.signal.aborted || Date.now() >= plan.expiresAtMs) return finish("unavailable");
      if (!confirmed) {
        await dismissDraft(binding, plan);
        if (!own()) return;
        setDeclined(true);
        setBusy(undefined);
        working.current = false;
        return;
      }
      submitted = !pending;
      setBusy(pending ? "draftInspecting" : "draftSaving");
      finish(await applyDraft(binding, plan));
    } catch {
      finish(submitted ? "unknown" : "unavailable");
    }
  }

  function keyDown(event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) {
    if (event.nativeEvent.isComposing || event.keyCode === 229 || event.key !== "Enter" || event.repeat
      || event.altKey || event.shiftKey) return;
    const mac = /Mac/.test(navigator.platform);
    if (event.currentTarget.tagName === "TEXTAREA" && !(mac ? event.metaKey : event.ctrlKey)) return;
    event.preventDefault();
    event.stopPropagation();
    void submit();
  }

  return <Modal title={t("orchestration.draftTitle")} testId="fleet-draft-modal" returnFocus={opener}
    initialFocus='[data-testid="fleet-draft-close"]' onCancel={() => void leave()} closeLabel={t("orchestration.personalClose")}
    footer={<>
      <Button data-testid="fleet-draft-close" onClick={() => void leave()}>{t("orchestration.personalClose")}</Button>
      {result ? <Button data-testid="fleet-draft-again" variant="primary" ref={retry} onClick={again}>
        {t("orchestration.draftAgain")}
      </Button> : pending !== undefined && <Button data-testid="fleet-draft-review" variant="primary"
        ref={confirm} busy={!!busy} onClick={() => void submit()}>
        {t(pending ? "orchestration.draftCheck" : "orchestration.draftReview")}
      </Button>}
    </>}>
    <div className="space-y-3 break-words text-xs text-[var(--taomni-text)]">
      {pending !== undefined && <p data-testid="fleet-draft-scope">
        {t(pending ? "orchestration.draftPending" : "orchestration.draftAccount", { name: account.name })}
      </p>}
      {pending === false && <>
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.draftLifetime", { time: time(accounts.expiresAtMs) })}</p>
        <p>{t("orchestration.draftGuide")}</p>
        {validate && invalid && <p role="alert" data-testid="fleet-draft-invalid">{t("orchestration.draftInvalid")}</p>}
        <label className="block">{t("orchestration.draftRecipient")}
          <input ref={address} className="taomni-input w-full" value={data.to} data-testid="fleet-draft-recipient"
            inputMode="email" spellCheck={false} autoComplete="off" disabled={!!busy} required onKeyDown={keyDown}
            aria-invalid={validate && invalidTo} aria-describedby={validate && invalidTo ? uid + "-to" : undefined}
            onChange={(e) => change("to", e.target.value)} />
        </label>
        {validate && invalidTo && <p id={uid + "-to"}>{t("orchestration.draftAddressInvalid")}</p>}
        <label className="block">{t("orchestration.draftSubject")}
          <input ref={subject} className="taomni-input w-full" value={data.subject} data-testid="fleet-draft-subject"
            spellCheck={false} autoComplete="off" disabled={!!busy} required onKeyDown={keyDown}
            aria-invalid={validate && invalidSubject} aria-describedby={validate && invalidSubject ? uid + "-subject" : undefined}
            onChange={(e) => change("subject", e.target.value)} />
        </label>
        {validate && invalidSubject && <p id={uid + "-subject"}>{t("orchestration.draftSubjectInvalid")}</p>}
        <label className="block">{t("orchestration.draftText")}
          <textarea ref={text} className="taomni-input w-full resize-y" rows={6} value={data.text} data-testid="fleet-draft-text"
            spellCheck={false} autoComplete="off" disabled={!!busy} required onKeyDown={keyDown}
            aria-invalid={validate && invalidText} aria-describedby={validate && invalidText ? uid + "-text" : undefined}
            onChange={(e) => change("text", e.target.value)} />
        </label>
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.draftCounter", { count: encoder.encode(data.text).length })}</p>
        {validate && invalidText && <p id={uid + "-text"}>{t("orchestration.draftTextInvalid")}</p>}
      </>}
      {busy && <p role="status">{t(`orchestration.${busy}`)}</p>}
      {declined && !pending && <p role="status" data-testid="fleet-draft-declined">{t("orchestration.draftDismissed")}</p>}
      {result && <p role="status" data-testid="fleet-draft-result" className="select-text">
        {t(`orchestration.${outcomes[result]}`)}
      </p>}
    </div>
  </Modal>;
}
