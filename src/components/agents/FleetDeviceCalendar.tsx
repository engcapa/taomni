import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import {
  availabilityVersion, checkPersonal, clearPersonal, type AccountList, type DeviceEvent,
  type DeviceMode, type LocalAccount, type MailBinding,
} from "../../lib/orchestration/personalMail";
import {
  confirmDevice, deviceStatus, deviceTitle, dismissDevice, durations, eventRange, inCreationWindow,
  newDeviceTime, parseOffset, parseStart, reviewDevice, reviewDeviceRemoval,
  type CalendarEffect, type CalendarStatus, type DeviceList, type DeviceOffer,
} from "../../lib/orchestration/deviceCalendar";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { FleetDeviceAvailability } from "./FleetDeviceAvailability";

interface Props {
  binding: MailBinding;
  accounts: AccountList;
  account: LocalAccount;
  current: () => boolean;
  close: () => void;
  again: () => void;
  opener?: HTMLElement;
}

type Busy = "loading" | "review" | "reading" | "writing";
type Result = CalendarStatus | "unavailable" | "availabilityError" | "unknown";
const outcomes = {
  availabilityError: "availabilityFailed",
  created: "deviceCreated", removed: "deviceRemoved", present: "devicePresent",
  missing: "deviceMissing", changed: "deviceChanged", unavailable: "deviceUnavailable", unknown: "deviceUnknown",
} as const;
const states = {
  loading: "deviceLoading", review: "deviceReviewing", reading: "deviceReading", writing: "deviceWriting",
} as const;
const labels = {
  create: "deviceCreate", list: "deviceList", remove: "deviceRemove", recover: "deviceRecover",
} as const;
const pageSize = 8;
const encoder = new TextEncoder();

export function FleetDeviceCalendar({ binding, accounts, account, current, close, again, opener }: Props) {
  const t = useT();
  const { locale } = useLocale();
  const uid = useId();
  const [busy, setBusy] = useState<Busy | undefined>("loading");
  const [pending, setPending] = useState<CalendarEffect | null>();
  const [result, setResult] = useState<Result>();
  const [editor, setEditor] = useState(false);
  const [availability, setAvailability] = useState(false);
  const [dirty, setDirty] = useState(false);
  const [title, setTitle] = useState("");
  const [time, setTime] = useState(() => newDeviceTime());
  const [declined, setDeclined] = useState<DeviceMode>();
  const [validate, setValidate] = useState(false);
  const [book, setBook] = useState<DeviceList>();
  const [first, setFirst] = useState(0);
  const [selected, setSelected] = useState("");
  const heading = useRef<HTMLInputElement>(null);
  const date = useRef<HTMLInputElement>(null);
  const offset = useRef<HTMLInputElement>(null);
  const action = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLButtonElement>(null);
  const againButton = useRef<HTMLButtonElement>(null);
  const choice = useRef<HTMLSelectElement>(null);
  const active = useRef(false);
  const working = useRef(false);
  const writing = useRef(false);
  const quitting = useRef(false);
  const checking = useRef<Promise<void> | undefined>(undefined);
  const dialog = useRef<AbortController | undefined>(undefined);
  const expiry = useRef<number | undefined>(undefined);
  const own = () => active.current && current();
  const offsetMinutes = parseOffset(time.offset);
  const startMs = parseStart(time.date, offsetMinutes ?? 0);
  const timeInvalid = startMs === undefined || (offsetMinutes !== undefined && !inCreationWindow(startMs));
  const titleInvalid = !deviceTitle(title);
  const invalid = timeInvalid || titleInvalid || offsetMinutes === undefined;
  const rows = book?.rows.slice(first, first + pageSize) ?? [];
  const row = rows.find((item) => item.eventRef === selected);

  function retire(status: Result) {
    if (!own()) return;
    active.current = false;
    window.clearTimeout(expiry.current);
    dialog.current?.abort();
    void clearPersonal(binding).catch(() => {});
    setEditor(false);
    setAvailability(false);
    setTitle("");
    setTime(newDeviceTime());
    setDirty(false);
    setBook(undefined);
    setSelected("");
    setPending(undefined);
    setDeclined(undefined);
    setBusy(undefined);
    setResult(status);
  }

  useLayoutEffect(() => {
    let alive = true;
    active.current = true;
    queueMicrotask(() => {
      if (!alive || !own()) return;
      void deviceStatus(binding, accounts, account.accountRef).then((value) => {
        if (!alive || !own()) return;
        setPending(value);
        setBusy(undefined);
      }).catch(() => { if (alive) retire("unavailable"); });
    });
    return () => {
      alive = false;
      active.current = false;
      window.clearTimeout(expiry.current);
      dialog.current?.abort();
    };
  }, [binding, accounts, account]);

  useLayoutEffect(() => {
    if (busy || quitting.current) return;
    if (result) againButton.current?.focus();
    else if (declined === "list") list.current?.focus();
    else if (declined || pending) action.current?.focus();
    else if (book) (choice.current ?? againButton.current)?.focus();
    else if (editor) heading.current?.focus();
    else list.current?.focus();
  }, [busy, pending, result, editor, book, availability]);

  useEffect(() => {
    if (pending === undefined || result || availability) return;
    const handle = window.setInterval(() => {
      if (own() && !working.current && !checking.current && !quitting.current) {
        checking.current = checkPersonal(binding).catch(() => retire("unavailable"))
          .finally(() => { checking.current = undefined; });
      }
    }, 2000);
    return () => window.clearInterval(handle);
  }, [binding, pending, result, availability]);

  async function showAvailability() {
    if (!own() || working.current || busy || quitting.current || pending !== null
      || editor || book || accounts.version !== availabilityVersion) return;
    working.current = true;
    setBusy("loading");
    await checking.current;
    if (!own()) return;
    working.current = false;
    setBusy(undefined);
    setDeclined(undefined);
    setAvailability(true);
  }

  async function leave() {
    if (dialog.current || quitting.current) return;
    if (writing.current && !result) return retire("unknown");
    if (!dirty || result) return close();
    if (!own()) return;
    quitting.current = true;
    const controller = new AbortController();
    dialog.current = controller;
    const discard = await confirmAppDialog({
      title: t("orchestration.deviceDiscardTitle"), message: t("orchestration.deviceDiscardBody"),
      confirmLabel: t("orchestration.deviceDiscard"), danger: true, signal: controller.signal,
    });
    dialog.current = undefined;
    quitting.current = false;
    if (!own() || controller.signal.aborted) return;
    if (discard) close();
    else heading.current?.focus();
  }

  function edit() {
    setDirty(true);
    setDeclined(undefined);
  }

  function move(index: number) {
    setFirst(index);
    setSelected("");
    setDeclined(undefined);
    choice.current?.focus();
  }

  function question(plan: DeviceOffer) {
    const details = plan.calendar;
    const lead = t("orchestration.deviceAccount", { name: plan.name, version: plan.version });
    const scope = t("orchestration.deviceScope");
    const warning = t("orchestration.deviceBackup");
    if (details.mode === "recover") return [lead, scope, t("orchestration.deviceVerify", {
      operation: t(details.operation === "create" ? "orchestration.deviceCreate" : "orchestration.deviceRemove"),
      time: new Date(details.startedAtMs).toLocaleString(locale),
    })].join("\n");
    if (details.mode === "list") return [lead, scope, t("orchestration.deviceListQuestion")].join("\n");
    return [
      lead, details.event.title, eventRange(details.event), scope, warning,
      t(details.mode === "remove" ? "orchestration.deviceRemoveQuestion" : "orchestration.deviceCreateQuestion"),
    ].join("\n");
  }

  async function submit(mode: DeviceMode, event?: DeviceEvent) {
    if (!own() || working.current || busy || quitting.current || pending === undefined) return;
    working.current = true;
    setDeclined(undefined);
    setBusy("review");
    try {
      await checking.current;
      if (!own()) return;
      let plan: DeviceOffer;
      if (mode === "remove") {
        if (!book || !row) return retire("unavailable");
        plan = await reviewDeviceRemoval(binding, accounts, account.accountRef, book, row.eventRef);
      } else if (mode === "create") {
        if (!event || !editor) return retire("unavailable");
        plan = await reviewDevice(binding, accounts, account.accountRef, { mode, ...event }, pending);
      } else {
        plan = await reviewDevice(binding, accounts, account.accountRef, { mode }, pending);
      }
      if (!own()) return;
      const controller = new AbortController();
      const overlapping = quitting.current;
      if (!overlapping) dialog.current = controller;
      const deadline = window.setTimeout(() => controller.abort(), Math.max(0, plan.expiresAtMs - Date.now()));
      let answer = false;
      try {
        answer = !overlapping && await confirmAppDialog({
          title: t("orchestration.deviceTitle"), message: question(plan),
          confirmLabel: t("orchestration." + labels[mode]), danger: true, signal: controller.signal,
        });
      } finally {
        window.clearTimeout(deadline);
        if (!overlapping) dialog.current = undefined;
      }
      if (!own()) return;
      if (controller.signal.aborted || Date.now() >= plan.expiresAtMs) return retire("unavailable");
      if (!answer) {
        await dismissDevice(binding, plan);
        if (!own()) return;
        setDeclined(mode);
        working.current = false;
        setBusy(undefined);
        return;
      }
      writing.current = mode === "create" || mode === "remove";
      setBusy(writing.current ? "writing" : "reading");
      const response = await confirmDevice(binding, plan);
      if (!own()) return;
      if (response.mode === "list") {
        setBook(response);
        expiry.current = window.setTimeout(() => retire(writing.current ? "unknown" : "unavailable"),
          Math.max(0, response.expiresAtMs - Date.now()));
        working.current = false;
        setBusy(undefined);
      } else {
        retire(response.status);
      }
    } catch {
      retire(writing.current ? "unknown" : "unavailable");
    }
  }

  function create() {
    if (invalid || startMs === undefined || offsetMinutes === undefined || !durations.includes(time.duration)) {
      setValidate(true);
      (titleInvalid ? heading : timeInvalid ? date : offset).current?.focus();
      return;
    }
    void submit("create", { title, startMs, endMs: startMs + time.duration * 60000, offsetMinutes });
  }

  function keyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing || event.keyCode === 229 || event.key !== "Enter" || event.repeat
      || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    event.preventDefault();
    event.stopPropagation();
    create();
  }

  return <Modal title={t("orchestration.deviceTitle")} testId="fleet-device-modal" returnFocus={opener}
    initialFocus='[data-testid="fleet-device-close"]' onCancel={() => void leave()} closeLabel={t("orchestration.personalClose")}
    footer={<>
      <Button data-testid="fleet-device-close" onClick={() => void leave()}>{t("orchestration.personalClose")}</Button>
      {(result || book) && <Button data-testid="fleet-device-again" ref={againButton}
        variant={result ? "primary" : "default"} disabled={!!busy} onClick={again}>{t("orchestration.deviceAgain")}</Button>}
      {pending === null && !editor && !book && !availability && <>
        <Button data-testid="fleet-device-list" ref={list} busy={!!busy} onClick={() => void submit("list")}>
          {t("orchestration.deviceList")}
        </Button>
        {accounts.version === availabilityVersion && <Button data-testid="fleet-availability-open"
          disabled={!!busy} onClick={() => void showAvailability()}>{t("orchestration.availabilityTitle")}</Button>}
        <Button data-testid="fleet-device-new" variant="primary" disabled={!!busy} onClick={() => {
          setDeclined(undefined); setTime(newDeviceTime()); setEditor(true);
        }}>{t("orchestration.deviceNew")}</Button>
      </>}
      {editor && <Button ref={action} data-testid="fleet-device-review" variant="primary" busy={!!busy} onClick={create}>
        {t("orchestration.deviceReview")}
      </Button>}
      {pending && <Button ref={action} data-testid="fleet-device-recover" variant="primary" busy={!!busy}
        onClick={() => void submit("recover")}>{t("orchestration.deviceRecover")}</Button>}
      {book && row && <Button ref={action} data-testid="fleet-device-remove" variant="danger" busy={!!busy}
        onClick={() => void submit("remove")}>{t("orchestration.deviceReviewRemoval")}</Button>}
    </>}>
    <div className="space-y-3 break-words text-xs text-[var(--taomni-text)]">
      {!result && <>
        <p data-testid="fleet-device-account">{t("orchestration.deviceAccount", { name: account.name, version: accounts.version })}</p>
        {!availability && <>
          <p data-testid="fleet-device-scope">{t("orchestration.deviceScope")}</p>
          <p className="text-ui-warning" data-testid="fleet-device-backup">{t("orchestration.deviceBackup")}</p>
        </>}
      </>}
      {pending === null && !editor && !book && accounts.version !== availabilityVersion
        && <p data-testid="fleet-availability-upgrade">{t("orchestration.availabilityUpgrade")}</p>}
      {availability && <FleetDeviceAvailability source={{ binding, accounts, account }} current={own}
        back={() => setAvailability(false)} again={again} unavailable={() => retire("availabilityError")} />}
      {pending && <p data-testid="fleet-device-pending" role="status">
        {t(pending === "create" ? "orchestration.devicePendingCreate" : "orchestration.devicePendingRemove")}
      </p>}
      {editor && <>
        <p>{t("orchestration.deviceGuide")}</p>
        {validate && invalid && <p role="alert" id={uid} data-testid="fleet-device-invalid">{t("orchestration.deviceInvalid")}</p>}
        <label className="block">{t("orchestration.deviceName")}
          <input className="taomni-input w-full" data-testid="fleet-device-title" ref={heading} value={title} disabled={!!busy}
            required spellCheck={false} autoComplete="off" onKeyDown={keyDown}
            aria-invalid={validate && titleInvalid} aria-describedby={validate && titleInvalid ? uid + "-title" : undefined}
            onChange={(e) => { edit(); setTitle(e.target.value); }} />
        </label>
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.deviceCounter", { count: encoder.encode(title).length })}</p>
        {validate && titleInvalid && <p id={uid + "-title"}>{t("orchestration.deviceTitleError")}</p>}
        <label className="block">{t("orchestration.deviceWhen")}
          <input className="taomni-input w-full" data-testid="fleet-device-start" ref={date} value={time.date} disabled={!!busy}
            required autoComplete="off" spellCheck={false} onKeyDown={keyDown}
            aria-invalid={validate && timeInvalid} aria-describedby={validate && timeInvalid ? uid + "-when" : undefined}
            onChange={(e) => { edit(); setTime({ ...time, date: e.target.value }); }} />
        </label>
        {validate && timeInvalid && <p id={uid + "-when"}>{t("orchestration.deviceTimeError")}</p>}
        <div className="flex flex-wrap gap-3">
          <label className="min-w-0 flex-1">{t("orchestration.deviceOffset")}
            <input className="taomni-input w-full" ref={offset} value={time.offset} data-testid="fleet-device-offset" disabled={!!busy}
              required autoComplete="off" spellCheck={false} onKeyDown={keyDown}
              aria-invalid={validate && offsetMinutes === undefined}
              aria-describedby={validate && offsetMinutes === undefined ? uid + "-offset" : undefined}
              onChange={(e) => { edit(); setTime({ ...time, offset: e.target.value }); }} />
          </label>
          <label className="min-w-0 flex-1">{t("orchestration.deviceDuration")}
            <select className="taomni-input w-full" data-testid="fleet-device-duration" value={time.duration} disabled={!!busy}
              onChange={(e) => { edit(); setTime({ ...time, duration: Number(e.target.value) }); }}>
              {durations.map((n) => <option key={n} value={n}>{t("orchestration.deviceMinutes", { count: n })}</option>)}
            </select>
          </label>
        </div>
        {validate && offsetMinutes === undefined && <p id={uid + "-offset"}>{t("orchestration.deviceOffsetError")}</p>}
      </>}
      {book && <div data-testid="fleet-device-book" className="space-y-2">
        {book.rows.length === 0 ? <p role="status">{t("orchestration.deviceEmpty")}</p> : <>
          <p>{t("orchestration.deviceTemporary")}</p>
          <label className="block">{t("orchestration.deviceChoose")}
            <select className="taomni-input w-full" data-testid="fleet-device-choice" ref={choice}
              disabled={!!busy} value={selected} onChange={(e) => { setSelected(e.target.value); setDeclined(undefined); }}>
              <option value="">{t("orchestration.deviceSelect")}</option>
              {rows.map((entry, index) => <option key={entry.eventRef} value={entry.eventRef}>
                {first + index + 1} · {entry.title}
              </option>)}
            </select>
          </label>
          {book.rows.length > pageSize && <div className="flex flex-wrap items-center gap-2">
            <Button disabled={!!busy || !first} data-testid="fleet-device-back" onClick={() => move(first - pageSize)}>
              {t("orchestration.deviceBack")}
            </Button>
            <span data-testid="fleet-device-page" role="status">{t("orchestration.devicePage", {
              first: first + 1, last: first + rows.length, count: book.rows.length,
            })}</span>
            <Button disabled={!!busy || first + rows.length >= book.rows.length} data-testid="fleet-device-next"
              onClick={() => move(first + pageSize)}>{t("orchestration.deviceNext")}</Button>
          </div>}
          {row && <div data-testid="fleet-device-detail" className="select-text space-y-1">
            <p><bdi>{row.title}</bdi></p>
            <p>{eventRange(row)}</p>
          </div>}
        </>}
      </div>}
      {busy && <p role="status">{t("orchestration." + states[busy])}</p>}
      {declined && <p data-testid="fleet-device-declined" role="status">{t("orchestration.deviceDeclined")}</p>}
      {result && <p role="status" data-testid="fleet-device-result">{t("orchestration." + outcomes[result])}</p>}
    </div>
  </Modal>;
}
