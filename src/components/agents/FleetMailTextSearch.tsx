import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { checkPersonal, clearPersonal } from "../../lib/orchestration/personalMail";
import {
  findText, listText, reviewText, textFolder, textQuery, type TextList, type TextReview, type TextSource,
} from "../../lib/orchestration/personalTextSearch";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

interface Props {
  source: TextSource;
  initialFolder: string;
  current: () => boolean;
  close: () => void;
  again: () => void;
  opener?: HTMLElement;
}

type View = { step: "folder" | "failed" | "cancelled" | "expired" }
  | { step: "select"; list: TextList; offer: TextReview }
  | { step: "results"; matches: { subject: string; matched: boolean }[] };

export function FleetMailTextSearch({ source, initialFolder, current, close, again, opener }: Props) {
  const t = useT();
  const { binding, account, accounts } = source;
  const [view, setView] = useState<View>({ step: "folder" });
  const [folder, setFolder] = useState(initialFolder);
  const [checked, setChecked] = useState<string[]>([]);
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState(false);
  const mounted = useRef(false);
  const retired = useRef(false);
  const active = useRef(false);
  const deadline = useRef(accounts.expiresAtMs);
  const timer = useRef<number | undefined>(undefined);
  const question = useRef<AbortController | undefined>(undefined);
  const poll = useRef<Promise<void> | undefined>(undefined);
  const keyword = useRef<HTMLInputElement>(null);
  const restart = useRef<HTMLButtonElement>(null);
  const choices = view.step === "select" ? view.list.page.items : [];
  const selected = choices.filter((item) => checked.includes(item.messageRef));
  const ready = view.step === "folder" ? textFolder(folder)
    : view.step === "select" && selected.length > 0 && textQuery(query);
  const entering = view.step === "folder" || (view.step === "select" && choices.length > 0);
  const own = () => mounted.current && !retired.current && current() && !document.hidden;

  function retire(reason: "failed" | "cancelled" | "expired") {
    if (!mounted.current || retired.current) return;
    retired.current = true;
    question.current?.abort();
    window.clearTimeout(timer.current);
    void clearPersonal(binding).catch(() => {});
    setBusy(false);
    setChecked([]);
    setQuery("");
    setFolder("");
    setView({ step: reason });
  }

  function arm(expires: number) {
    deadline.current = expires;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => retire("expired"), Math.max(0, expires - Date.now()));
  }

  useLayoutEffect(() => {
    mounted.current = true;
    const hide = () => { if (document.hidden) retire("expired"); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      mounted.current = false;
      question.current?.abort();
      window.clearTimeout(timer.current);
      document.removeEventListener("visibilitychange", hide);
    };
  }, []);

  useLayoutEffect(() => {
    if (!busy && view.step === "select" && choices.length) keyword.current?.focus({ preventScroll: true });
    if (!busy && !entering) restart.current?.focus({ preventScroll: true });
  }, [busy, view.step, entering, choices.length]);

  useEffect(() => {
    if (view.step !== "select" && view.step !== "results") return;
    const interval = window.setInterval(() => {
      if (!own() || poll.current || active.current) return;
      poll.current = checkPersonal(binding).catch(() => retire("failed"))
        .finally(() => { poll.current = undefined; });
    }, 2000);
    return () => window.clearInterval(interval);
  }, [view.step, binding]);

  async function decide() {
    if (active.current || !own() || !ready || Date.now() >= deadline.current) return;
    active.current = true;
    setBusy(true);
    const controller = new AbortController();
    question.current = controller;
    const live = () => own() && !controller.signal.aborted && Date.now() < deadline.current;
    try {
      await poll.current;
      if (!live()) return;
      if (view.step === "folder") {
        const offer = await reviewText(source, folder);
        if (!live()) return;
        arm(offer.expiresAtMs);
        const title = t("orchestration.mailTextInspect");
        const yes = await confirmAppDialog({
          signal: controller.signal, title, confirmLabel: title,
          message: t("orchestration.mailTextExplain", {
            name: offer.name, folder: offer.folder, version: offer.version,
          }),
        });
        if (!live()) return;
        if (!yes) return retire("cancelled");
        const list = await listText(source, offer);
        if (!live()) return;
        setView({ step: "select", offer, list });
      } else if (view.step === "select") {
        const title = t("orchestration.mailTextFind");
        const subjects = selected.map((item, i) => `${i + 1}. ${item.subject}`).join("\n");
        const yes = await confirmAppDialog({
          signal: controller.signal, title, confirmLabel: title, danger: true,
          message: t("orchestration.mailTextConfirm", { name: account.name, version: accounts.version,
            folder: view.offer.folder, count: selected.length, query, subjects }),
        });
        if (!live()) return;
        if (!yes) return retire("cancelled");
        const matches = await findText(source, view.offer, view.list, query, selected);
        if (!live()) return;
        setChecked([]);
        setQuery("");
        setView({ step: "results", matches });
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
    if (event.key !== "Enter" || event.repeat || event.nativeEvent.isComposing || event.keyCode === 229
      || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    event.stopPropagation();
    void decide();
  }

  return <Modal title={t("orchestration.mailTextTitle")} testId="fleet-text-mail-modal" returnFocus={opener}
    initialFocus='[data-testid="fleet-text-mail-close"]' onCancel={close} closeLabel={t("orchestration.personalClose")}
    footer={<>
      <Button data-testid="fleet-text-mail-close" onClick={close}>{t("orchestration.personalClose")}</Button>
      {entering ? <Button data-testid="fleet-text-mail-review" variant="primary" busy={busy} disabled={!ready || busy}
        onClick={() => void decide()}>{t(view.step === "folder" ? "orchestration.mailTextInspect" : "orchestration.mailTextFind")}</Button>
        : <Button ref={restart} data-testid="fleet-text-mail-again" variant="primary" onClick={again}>
          {t("orchestration.personalAgain")}
        </Button>}
    </>}>
    <div className="min-w-0 space-y-3 break-words text-xs text-[var(--taomni-text)]" aria-busy={busy}>
      {(entering || view.step === "results" || view.step === "select") && <>
        <p data-testid="fleet-text-mail-account"><bdi>{account.name}</bdi> · Mail {accounts.version}</p>
        <p>{t("orchestration.mailTextHint")}</p>
      </>}
      {view.step === "folder" && <>
        <label className="block">{t("orchestration.personalFolder")}
          <input data-testid="fleet-text-mail-folder" autoComplete="off" spellCheck={false} value={folder}
            className="taomni-input w-full" disabled={busy} onKeyDown={key} onChange={(e) => setFolder(e.target.value)} />
        </label>
        {!ready && <p role="alert">{t("orchestration.personalFolderHint")}</p>}
      </>}
      {view.step === "select" && <>
        {view.list.page.limited && <p data-testid="fleet-text-mail-limited">{t("orchestration.mailTextLimited")}</p>}
        {!choices.length ? <p role="status">{t("orchestration.mailTextEmpty")}</p> : <>
          <label className="block">{t("orchestration.mailTextQuery")}
            <input ref={keyword} autoComplete="off" spellCheck={false} disabled={busy} data-testid="fleet-text-mail-query"
              className="taomni-input w-full" value={query} onKeyDown={key}
              onChange={(e) => { setChecked([]); setQuery(e.target.value); }} />
          </label>
          {query && !textQuery(query) && <p role="alert" data-testid="fleet-text-mail-invalid">{t("orchestration.mailTextInvalid")}</p>}
          <fieldset className="space-y-1" disabled={busy || !textQuery(query)}>
            <legend className="break-all" data-testid="fleet-text-mail-scope">
              {t("orchestration.mailTextChoices", { folder: view.offer.folder, count: selected.length })}
            </legend>
            {choices.map((item, i) => <label key={item.messageRef} className="flex min-h-6 items-start gap-2">
              <input type="checkbox" className="taomni-checkbox" data-testid={`fleet-text-mail-item-${i + 1}`}
                checked={checked.includes(item.messageRef)} onChange={(e) => {
                  const value = e.target.checked;
                  setChecked((ids) => value ? [...ids, item.messageRef] : ids.filter((id) => id !== item.messageRef));
                }} />
              <bdi className="break-all">{item.subject}</bdi>
            </label>)}
          </fieldset>
        </>}
      </>}
      {view.step === "results" && <section data-testid="fleet-text-mail-results" aria-live="polite" className="space-y-2 select-text">
        <p>{t("orchestration.mailTextSummary", { folder, count: view.matches.filter((r) => r.matched).length, total: view.matches.length })}</p>
        <ul>{view.matches.map((item) => <li key={item.subject} className="break-all">
          {t(item.matched ? "orchestration.mailTextHit" : "orchestration.mailTextMiss")} · <bdi>{item.subject}</bdi>
        </li>)}</ul>
        <p>{t("orchestration.personalTemporary")}</p>
      </section>}
      {busy && <p role="status">{t("orchestration.mailTextRunning")}</p>}
      {(view.step === "failed" || view.step === "expired" || view.step === "cancelled") && <p role="alert" data-testid="fleet-text-mail-status">
        {t(view.step === "failed" ? "orchestration.mailTextFailed" : view.step === "expired"
          ? "orchestration.personalExpired" : "orchestration.personalDismissed")}
      </p>}
    </div>
  </Modal>;
}
