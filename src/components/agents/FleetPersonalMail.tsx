import { usePrivateRegistry } from "./usePrivateRegistry";
import { MailSearch } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import { reviewAgenda, runAgenda, type AgendaDays, type AgendaPage } from "../../lib/orchestration/personalAgenda";
import { AgendaRange, AgendaResults, agendaTime } from "./FleetPersonalAgenda";
import {
  checkPersonal, clearPersonal, deviceVersion, localAccounts, readLocalMessage, reviewLocal, runLocal, validLookup,
  type LocalAccount, type LocalBody, type MailAction, type MailBinding, type MailResults, type MailReview, type MessageChoice,
} from "../../lib/orchestration/personalMail";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Modal } from "../ui/Modal";
import { FleetDeviceCalendar } from "./FleetDeviceCalendar";
import { FleetPersonalDraft } from "./FleetPersonalDraft";
import { FleetPersonalMessage } from "./FleetPersonalMessage";
import { FleetMailTextSearch } from "./FleetMailTextSearch";
import { FleetMailAttachments } from "./FleetMailAttachments";
import { attachmentLabel } from "../../lib/orchestration/mailAttachments";

interface Selection extends MailBinding {
  epoch: number;
}

function live({ epoch, generation }: Selection) {
  const owner = fleet.getState();
  const auth = vault.getState();
  return owner.connected && owner.windowLabel === "main" && owner.generation === generation
    && !!owner.subscriptionId && owner.capabilities.includes("personal.mail") && auth.securityEpoch === epoch
    && auth.state === "unlocked" && !auth.requiresUnlock && !auth.transitionPending;
}

export function FleetPersonalMail() {
  const t = useT();
  const generation = fleet((s) => s.generation);
  const allowed = fleet((s) => !!s.subscriptionId && s.windowLabel === "main" && s.connected && s.capabilities.includes("personal.mail"));
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const [target, setTarget] = useState<Selection>();
  const [opener, setOpener] = useState<HTMLElement>();
  const tracking = usePrivateRegistry("mail", unlocked, () => setTarget(undefined));
  const visible = tracking && unlocked && allowed && generation.length > 0;
  useLayoutEffect(() => {
    if (target && !live(target)) setTarget(undefined);
  }, [visible, generation, epoch, target]);
  if (!visible) return null;
  const open = () => setTarget({ generation, epoch, context: crypto.randomUUID() });
  return <>
    <IconButton data-testid="fleet-personal-open" label={t("orchestration.personalTitle")}
      className="taomni-btn px-1.5 py-1" onClick={(e) => { setOpener(e.currentTarget); open(); }}>
      <MailSearch className="size-3.5" />
    </IconButton>
    {target && target.generation === generation && target.epoch === epoch && <Lookup key={target.context}
      target={target} again={open} close={() => setTarget(undefined)} opener={opener} />}
  </>;
}

function Accounts({ accounts, value, choose, disabled }: {
  accounts: LocalAccount[];
  value: string;
  choose: (key: string) => void;
  disabled: boolean;
}) {
  const t = useT();
  const label = t("orchestration.personalAccount");
  const options = [{ label: t("orchestration.personalChoose"), value: "" },
    ...accounts.map((a) => ({ label: a.name, value: a.accountRef }))];
  if (options.length > 12) return <div className="min-w-0">
    <p>{label}</p>
    <ThemedSelect label={label} testId="fleet-personal-account" className="w-full" options={options} disabled={disabled}
      value={value} onChange={choose} />
  </div>;
  return <label className="block">{label}
    <select data-testid="fleet-personal-account" className="taomni-input w-full" value={value} disabled={disabled}
      onChange={(e) => choose(e.target.value)}>
      {options.map((row) => <option key={row.value} value={row.value}>{row.label}</option>)}
    </select>
  </label>;
}

function Results({ result }: { result: MailResults }) {
  const t = useT();
  return <div className="space-y-2 select-text" data-testid="fleet-personal-results" aria-live="polite">
    <p className="font-medium">{t(result.action === "mail.search" ? "orchestration.personalSubjects" : "orchestration.personalContacts")}</p>
    {result.page.items.length === 0 ? <p>{t("orchestration.personalNoMatches")}</p> :
      <ul className="space-y-1">
        {result.page.items.map((row, index) => <li key={index} className="break-all rounded border border-[var(--taomni-card-border)] px-3 py-2">
          {"subject" in row ? <bdi>{row.subject}</bdi> :
            <><bdi>{row.name}</bdi> <bdi className="taomni-mono">{row.email}</bdi></>}
        </li>)}
      </ul>}
    {result.page.limited && <p>{t("orchestration.personalLimited")}</p>}
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.personalTemporary")}</p>
  </div>;
}

type Notice = "personalAgendaFailed" | "personalBodyCancelled" | "personalBodyFailed" | "personalEmpty" | "personalDismissed" | "personalExpired" | "personalFailed";
type Working = "personalBodyLoading" | "personalLoading" | "personalReviewing" | "personalRunning";

function Lookup({ target, again, close, opener }: {
  target: Selection;
  again: () => void;
  close: () => void;
  opener?: HTMLElement;
}) {
  const t = useT();
  const [binding] = useState<MailBinding>(() => ({ context: target.context, generation: target.generation }));
  const [accounts, setAccounts] = useState<Awaited<ReturnType<typeof localAccounts>>>();
  const [accountRef, setAccountRef] = useState("");
  const { locale } = useLocale();
  const [action, setAction] = useState<MailAction | "calendar.list">("mail.search");
  const draftsAllowed = fleet((s) => s.capabilities.includes("personal.draft"));
  const [draft, setDraft] = useState(false);
  const [device, setDevice] = useState(false);
  const [textSearch, setTextSearch] = useState(false);
  const [attachments, setAttachments] = useState(false);
  const hasCalendar = fleet((s) => s.capabilities.includes("personal.calendar"));
  const deviceAllowed = hasCalendar && accounts?.version === deviceVersion;
  const [days, setDays] = useState<AgendaDays>(1);
  const [agenda, setAgenda] = useState<AgendaPage>();
  const [query, setQuery] = useState("");
  const [folder, setFolder] = useState("INBOX");
  const [notice, setNotice] = useState<Notice>();
  const [working, setWorking] = useState<Working | undefined>("personalLoading");
  const [prepareBody, setPrepareBody] = useState(false);
  const [offered, setOffered] = useState<MailReview>();
  const [body, setBody] = useState<LocalBody>();
  const checking = useRef<Promise<void> | undefined>(undefined);
  const [results, setResults] = useState<MailResults>();
  const active = useRef(false);
  const busy = useRef(false);
  const expiry = useRef<number | undefined>(undefined);
  const decision = useRef<AbortController | undefined>(undefined);
  const form = useRef<HTMLDivElement>(null);
  const retry = useRef<HTMLButtonElement>(null);
  const current = () => active.current && live(target);
  const lookup = { accountRef, action: action === "calendar.list" ? "mail.search" as const : action, query, prepareBody,
    folder: action === "mail.search" ? folder : null };
  const configured = accounts?.accounts.some((a) => a.accountRef === accountRef && a.calendar) === true;
  const valid = action === "calendar.list" ? configured : validLookup(lookup);
  const ready = !!accounts && !notice && !results && !agenda;

  useLayoutEffect(() => {
    if ((draft && !draftsAllowed) || (device && !deviceAllowed)) end("personalFailed");
  }, [draft, draftsAllowed, device, deviceAllowed]);

  function release() {
    active.current = false;
    window.clearTimeout(expiry.current);
    decision.current?.abort();
    void clearPersonal(binding).catch(() => {});
  }

  function end(message: Notice) {
    if (!current()) return;
    release();
    setResults(undefined);
    setOffered(undefined);
    setBody(undefined);
    setAgenda(undefined);
    setAccounts(undefined);
    setAccountRef("");
    setQuery("");
    setFolder("");
    setWorking(undefined);
    setNotice(message);
  }

  function limit(expiresAtMs: number) {
    window.clearTimeout(expiry.current);
    expiry.current = window.setTimeout(() => end("personalExpired"), Math.max(0, expiresAtMs - Date.now()));
  }

  useLayoutEffect(() => {
    let cancelled = false;
    queueMicrotask(() => {
      if (cancelled || !live(target)) return;
      active.current = true;
      limit(Date.now() + 180000);
      void localAccounts(binding).then((value) => {
        if (!current()) return;
        if (!value.accounts.length) return end("personalEmpty");
        limit(value.expiresAtMs);
        setAccounts(value);
        setWorking(undefined);
      }).catch(() => end("personalFailed"));
    });
    return () => {
      cancelled = true;
      if (active.current) release();
    };
  }, [binding, target]);

  useLayoutEffect(() => {
    const select = form.current?.querySelector<HTMLElement>('[data-testid="fleet-personal-message"]');
    if (select) select.focus();
    else if (notice || results || body || agenda) retry.current?.focus();
    else if (ready) form.current?.querySelector<HTMLElement>('[data-testid="fleet-personal-account"]')?.focus();
  }, [notice, results, ready, body, agenda]);

  useEffect(() => {
    if (!results && !body && !agenda) return;
    const handle = window.setInterval(() => {
      if (!checking.current && !busy.current && current()) {
        checking.current = checkPersonal(binding).catch(() => end("personalFailed"))
          .finally(() => { checking.current = undefined; });
      }
    }, 2000);
    return () => window.clearInterval(handle);
  }, [results, body, binding, agenda]);

  async function decideMessage(message: MessageChoice) {
    if (!results || !offered?.folder || busy.current || !current()) return;
    busy.current = true;
    setWorking("personalBodyLoading");
    try {
      // A pending freshness check must finish before consuming this page.
      await checking.current;
      if (!current()) return;
      const controller = new AbortController();
      decision.current = controller;
      const answer = await confirmAppDialog({
        title: t("orchestration.personalBodyTitle"), danger: true, confirmLabel: t("orchestration.personalBodyConfirm"),
        signal: controller.signal,
        message: t("orchestration.personalBodyQuestion", {
          name: offered.name, folder: offered.folder, version: offered.version, subject: message.subject,
        }),
      });
      decision.current = undefined;
      if (!current() || controller.signal.aborted) return;
      if (!answer) return end("personalBodyCancelled");
      if (Date.now() >= offered.expiresAtMs) return end("personalExpired");
      const content = await readLocalMessage(binding, offered, results, message.messageRef);
      if (!current()) return;
      setOffered(undefined);
      setResults(undefined);
      setBody(content);
      busy.current = false;
      setWorking(undefined);
    } catch {
      end("personalBodyFailed");
    }
  }

  async function review() {
    if (!valid || !accounts || busy.current || !current()) return;
    busy.current = true;
    setWorking("personalReviewing");
    try {
      const plan = action === "calendar.list" ? await reviewAgenda(binding, accounts, accountRef, days)
        : await reviewLocal(binding, accounts, lookup);
      if (!current()) return;
      limit(plan.expiresAtMs);
      const controller = new AbortController();
      decision.current = controller;
      const message = plan.action === "calendar.list" ? t("orchestration.personalAgendaQuestion", {
        name: plan.name, version: plan.version, scope: t("orchestration.personalDuration", { hours: plan.range.days * 24 }) + "\n" + t("orchestration.personalAgendaHint"),
        from: agendaTime(locale, plan.range.fromMs), until: agendaTime(locale, plan.range.untilMs),
      }) : t("orchestration.personalConfirmMessage", {
        name: plan.name, version: plan.version, query: plan.query,
        scope: plan.folder === null ? t("orchestration.personalContactScope")
          : t("orchestration.personalSubjectScope", { folder: plan.folder }),
        limit: t(plan.folder === null ? "orchestration.personalContactHint" : "orchestration.personalFolderHint")
          + (plan.prepareBody ? "\n" + t("orchestration.personalMetadata") : ""),
      });
      const answer = await confirmAppDialog({
        title: t("orchestration.personalReview"), danger: true, confirmLabel: t("orchestration.personalConfirm"),
        signal: controller.signal, message,
      });
      decision.current = undefined;
      if (!current() || controller.signal.aborted) return;
      if (!answer) return end("personalDismissed");
      if (Date.now() >= plan.expiresAtMs) return end("personalExpired");
      setWorking("personalRunning");
      if (plan.action === "calendar.list") {
        const page = await runAgenda(binding, plan);
        if (!current()) return;
        setAgenda(page);
      } else {
        const output = await runLocal(binding, plan);
        if (!current()) return;
        if (plan.prepareBody) setOffered(plan);
        setResults(output);
      }
      busy.current = false;
      setAccounts(undefined);
      setAccountRef("");
      setQuery("");
      setFolder("");
      setWorking(undefined);
    } catch {
      end(action === "calendar.list" ? "personalAgendaFailed" : "personalFailed");
    }
  }

  function keyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Escape" && event.currentTarget.type === "search" && query) {
      event.preventDefault();
      event.stopPropagation();
      setQuery("");
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (!event.repeat) void review();
    }
  }

  const selected = accounts?.accounts.find((row) => row.accountRef === accountRef);
  if (textSearch && ready && selected) {
    return <FleetMailTextSearch source={{ binding, accounts, account: selected }} initialFolder={folder} current={current}
      close={close} again={again} opener={opener} />;
  }
  if (device && ready && selected && deviceAllowed) {
    return <FleetDeviceCalendar binding={binding} accounts={accounts} account={selected}
      current={() => current() && fleet.getState().capabilities.includes("personal.calendar")}
      close={close} again={again} opener={opener} />;
  }
  if (draft && ready && selected && draftsAllowed) {
    return <FleetPersonalDraft binding={binding} accounts={accounts} account={selected}
      current={() => current() && fleet.getState().capabilities.includes("personal.draft")}
      close={close} again={again} opener={opener} />;
  }
  const partSource = attachments && accounts && ready && selected
    ? { binding, accounts, account: selected } : undefined;
  return <Modal title={t("orchestration.personalTitle")} testId="fleet-personal-modal"
    initialFocus='[data-testid="fleet-personal-close"]' onCancel={close} returnFocus={opener}
    closeLabel={t("orchestration.personalClose")} footer={<>
      <Button data-testid="fleet-personal-close" onClick={close}>{t("orchestration.personalClose")}</Button>
      {!partSource && ready && selected && deviceAllowed && <Button data-testid="fleet-personal-device" disabled={!!working} onClick={() => {
        setQuery("");
        setFolder("");
        setPrepareBody(false);
        setDevice(true);
      }}>{t("orchestration.deviceTitle")}</Button>}
      {!partSource && ready && selected && draftsAllowed && <Button data-testid="fleet-personal-draft" disabled={!!working} onClick={() => {
        setQuery("");
        setFolder("");
        setPrepareBody(false);
        setDraft(true);
      }}>{t("orchestration.draftTitle")}</Button>}
      {!partSource && ready && <Button data-testid="fleet-personal-confirm" variant="primary" disabled={!valid || !!working}
        onClick={() => void review()}>{t("orchestration.personalReview")}</Button>}
      {(notice || results || body || agenda) && <Button disabled={!!working} data-testid="fleet-personal-again" ref={retry} variant="primary"
        onClick={again}>{t("orchestration.personalAgain")}</Button>}
    </>}>
    {partSource && <FleetMailAttachments source={partSource} current={current} initialFolder={folder} again={again} />}
    {!partSource && <div ref={form} className="space-y-3 break-words text-xs text-[var(--taomni-text)]">
      <p data-testid="fleet-personal-scope">{t("orchestration.personalScope")}</p>
      {ready && <>
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.personalEligible")}</p>
        <Accounts accounts={accounts.accounts} value={accountRef} disabled={!!working}
          choose={(value) => { setAccountRef(value); setAction("mail.search"); setDays(1); setPrepareBody(false); setQuery(""); setFolder("INBOX"); }} />
        <label className="block">{t("orchestration.personalAction")}
          <select className="taomni-input w-full" data-testid="fleet-personal-action" value={action} disabled={!!working}
            onChange={(e) => {
              const value = e.target.value;
              setAction(value === "calendar.list" && configured ? value : value === "mail.search" ? value : "contacts.search");
              setDays(1);
              setPrepareBody(false);
              setQuery("");
              setFolder("INBOX");
            }}>
            <option value="mail.search">{t("orchestration.personalSubjects")}</option>
            <option value="contacts.search">{t("orchestration.personalContacts")}</option>
            {configured && <option value="calendar.list">{t("orchestration.personalAgenda")}</option>}
          </select>
        </label>
        {action === "calendar.list" ? <AgendaRange value={days} change={setDays} disabled={!!working} /> : <>
          {action === "mail.search" && <label className="block">{t("orchestration.personalFolder")}
            <input className="taomni-input w-full" data-testid="fleet-personal-folder" value={folder} disabled={!!working}
              autoComplete="off" spellCheck={false} onKeyDown={keyDown} onChange={(e) => { setPrepareBody(false); setFolder(e.target.value); }} />
          </label>}
          <p>{t(action === "mail.search" ? "orchestration.personalFolderHint" : "orchestration.personalContactHint")}</p>
          <label className="block">{t("orchestration.personalQuery")}
            <input type="search" className="taomni-input w-full" data-testid="fleet-personal-query" value={query}
              autoComplete="off" spellCheck={false} disabled={!!working} onKeyDown={keyDown} onChange={(e) => setQuery(e.target.value)} />
          </label>
          <p className="text-[var(--taomni-text-muted)]">{t("orchestration.personalQueryHint")}</p>
          {action === "mail.search" && <label className="flex min-h-6 items-start gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid="fleet-personal-prepare"
              checked={prepareBody} disabled={!!working} onChange={(e) => setPrepareBody(e.target.checked)} />
            {t("orchestration.personalPrepare")}
          </label>}
          {prepareBody && <p>{t("orchestration.personalMetadata")}</p>}
          {selected && action === "mail.search" && <div className="space-y-1 border-t border-[var(--taomni-card-border)] pt-2">
            <Button data-testid="fleet-personal-text" disabled={!!working} onClick={() => {
              if (busy.current || !current()) return;
              setQuery("");
              setPrepareBody(false);
              setTextSearch(true);
            }}>{t("orchestration.mailTextTitle")}</Button>
            <p className="text-[var(--taomni-text-muted)]">{t("orchestration.mailTextSeparate")}</p>
            <Button data-testid="fleet-mail-part-open" disabled={!!working || !attachmentLabel(selected.name)}
              onClick={() => {
                if (busy.current || !current() || !attachmentLabel(selected.name)) return;
                setPrepareBody(false);
                setQuery("");
                setAttachments(true);
              }}>{t("orchestration.partTitle")}</Button>
            <p className="text-[var(--taomni-text-muted)]">{t(attachmentLabel(selected.name)
              ? "orchestration.partSeparate" : "orchestration.partAlias")}</p>
          </div>}
        </>}
      </>}
      {working && <p role="status">{t(`orchestration.${working}`)}</p>}
      {notice && <p role="status" className="select-text" data-testid="fleet-personal-notice">
        {t(`orchestration.${notice}`)}
      </p>}
      {agenda && <AgendaResults page={agenda} />}
      {results && <Results result={results} />}
      {results && offered && <FleetPersonalMessage results={results} disabled={!!working}
        decide={(message) => void decideMessage(message)} />}
      {body && <section className="space-y-2 select-text" data-testid="fleet-personal-body" aria-live="polite">
        <p className="break-all font-medium"><bdi>{body.subject}</bdi></p>
        <div className="whitespace-pre-wrap break-words" dir="auto">{body.text}</div>
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.personalTemporary")}</p>
      </section>}
    </div>}
  </Modal>;
}
