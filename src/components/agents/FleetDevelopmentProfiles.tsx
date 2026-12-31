import { AppWindow } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { useLocale, useT } from "../../lib/i18n";
import {
  dismissDevProfile, getDevProfile, listDevProfiles, reviewDevProfile, saveDevProfile, validDevLabel, validDevPort,
  type ProfileInfo, type ProfilePage, type ProfileReview, type ProfileTarget,
} from "../../lib/orchestration/developmentProfiles";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useSessionStore } from "../../stores/sessionStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Modal } from "../ui/Modal";
import { useDeadline } from "./FleetApproval";
import { useLibraryCopy } from "./useLibraryCopy";

type Target = ProfileTarget & { epoch: number };
type Busy = "list" | "next" | "get" | "review" | "save" | "dismiss";

function current(target: Target) {
  const state = fleet.getState();
  const lock = vault.getState();
  return state.connected && !state.loading && state.windowLabel === "main"
    && state.generation === target.generation && state.subscriptionId === target.subscriptionId
    && state.capabilities.includes("session.devBrowser") && lock.securityEpoch === target.epoch
    && !lock.transitionPending && lock.state === "unlocked" && !lock.requiresUnlock;
}

export function FleetDevelopmentProfiles() {
  const t = useT();
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const generation = fleet((s) => s.generation);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.connected && !s.loading && s.windowLabel === "main"
    && s.capabilities.includes("session.devBrowser"));
  const [open, setOpen] = useState<{ opener: HTMLElement; target: Target }>();
  useLayoutEffect(() => {
    if (open && !current(open.target)) setOpen(undefined);
  }, [open, epoch, generation, subscriptionId, unlocked, allowed]);
  if (!allowed || !unlocked || !subscriptionId || !generation) return null;
  return <>
    <IconButton data-testid="fleet-dev-open" label={t("orchestration.devProfileOpen")} className="taomni-btn px-1.5 py-1"
      onClick={(event) => setOpen({ opener: event.currentTarget, target: { generation, epoch, subscriptionId } })}>
      <AppWindow className="size-3.5" />
    </IconButton>
    {open && current(open.target) && <Dialog {...open} close={() => setOpen(undefined)} />}
  </>;
}

const issues = {
  invalid: "orchestration.devProfileInvalid", expired: "orchestration.devProfileExpired",
  failed: "orchestration.devProfileError",
} as const;

function Dialog({ target, close, opener }: { target: Target; close: () => void; opener: HTMLElement }) {
  const t = useT();
  const { locale } = useLocale();
  const hint = useId();
  const library = useLibraryCopy(target, () => current(target));
  const [name, setName] = useState("");
  const [port, setPort] = useState("");
  const [original, setOriginal] = useState<ProfileInfo | null>(null);
  const [page, setPage] = useState<ProfilePage>();
  const [selected, setSelected] = useState("");
  const [view, setView] = useState<ProfileReview>();
  const [approved, setApproved] = useState(false);
  const [issue, setIssue] = useState<keyof typeof issues>();
  const [saved, setSaved] = useState<ProfileInfo>();
  const [unknown, setUnknown] = useState("");
  const [busy, setBusy] = useState<Busy>();
  const pending = useRef<Busy | undefined>(undefined);
  const held = useRef<ProfileReview | undefined>(undefined);
  const active = useRef(false);
  const sequence = useRef(0);
  const label = useRef<HTMLInputElement>(null);
  const number = useRef<HTMLInputElement>(null);
  const choice = useRef<HTMLSelectElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const item = page?.items.find((row) => row.operationId === selected && row.status === "matches");
  const expired = useDeadline(view?.expiresAtMs);
  const editing = !page && !saved && !view && !unknown;
  const badName = !validDevLabel(name) || original?.entry.name.toLowerCase() === ("Dev · " + name).toLowerCase();
  const badPort = !validDevPort(port);
  const format = (timestamp: number) => new Date(timestamp).toLocaleString(locale);
  const live = (id: number) => active.current && current(target) && id === sequence.current;
  const withdraw = (review: ProfileReview) => {
    if (current(target)) void dismissDevProfile(target, review).catch(() => undefined);
  };

  function reset() {
    setPage(undefined);
    setSaved(undefined);
    setUnknown("");
    setSelected("");
    setApproved(false);
    setView(undefined);
    held.current = undefined;
    setIssue(undefined);
    setOriginal(null);
    setName("");
    setPort("");
  }

  function leave() {
    if (library.open) { void library.leave(close); return; }
    if (pending.current !== "save") {
      active.current = false;
      close();
    }
  }

  useLayoutEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      if (held.current && pending.current !== "save") withdraw(held.current);
    };
  }, [target]);

  useLayoutEffect(() => {
    if (busy) return;
    if (expired && view) {
      withdraw(view);
      held.current = undefined;
      setView(undefined);
      setApproved(false);
      setIssue("expired");
    } else if (view || unknown || saved) cancel.current?.focus();
    else if (page) (choice.current ?? cancel.current)?.focus();
    else if (issue === "invalid" && !badName && badPort) number.current?.focus();
    else if (document.activeElement !== number.current) label.current?.focus();
  }, [busy, issue, page, saved, unknown, expired, view]);

  async function run(kind: Busy) {
    if (pending.current || !live(sequence.current)) return;
    if (kind === "save" && (!view || !approved || Date.now() >= view.expiresAtMs)) return;
    if (kind === "review" && (!editing || badName || badPort)) {
      setIssue("invalid");
      (badName ? label : number).current?.focus();
      return;
    }
    const id = ++sequence.current;
    pending.current = kind;
    setBusy(kind);
    setIssue(undefined);
    const failed = () => {
      if (!live(id)) return;
      if (kind === "save" && view) {
        reset();
        setUnknown(view.operationId);
      } else {
        if (kind === "dismiss") {
          held.current = undefined;
          setView(undefined);
          setApproved(false);
        }
        setIssue("failed");
      }
    };
    const timer = window.setTimeout(() => {
      if (!live(id)) return;
      failed();
      sequence.current++;
      pending.current = undefined;
      setBusy(undefined);
    }, 15_000);
    try {
      if (kind === "list" || kind === "next") {
        const after = kind === "next" ? page?.items.at(-1)?.operationId : undefined;
        if (kind === "next" && (!after || !page?.more)) return;
        const next = await listDevProfiles(target, after);
        if (!live(id)) return;
        reset();
        setPage(next);
      } else if (kind === "get" && item) {
        const info = await getDevProfile(target, item);
        if (!live(id)) return;
        reset();
        setOriginal(info);
        setPort(String(info.entry.port));
      } else if (kind === "review") {
        const review = await reviewDevProfile(target, name, port, original);
        if (!live(id)) { withdraw(review); return; }
        held.current = review;
        setView(review);
        setApproved(false);
      } else if (kind === "dismiss" && view) {
        await dismissDevProfile(target, view);
        if (!live(id)) return;
        held.current = undefined;
        setView(undefined);
        setApproved(false);
      } else if (kind === "save" && view) {
        const receipt = await saveDevProfile(target, view, approved);
        if (!live(id)) return;
        reset();
        setSaved(receipt);
        // Let the normal session library refresh its own cache. Do not
        // select a tab, navigate or expose its contents in this dialog.
        const sessions = useSessionStore.getState();
        if (sessions.loaded || sessions.loading) {
          const refresh = async () => {
            if (sessions.loading) await sessions.loadSessions();
            if (current(target)) await useSessionStore.getState().loadSessions();
          };
          void refresh().catch(() => undefined);
        }
      }
    } catch {
      failed();
    } finally {
      window.clearTimeout(timer);
      if (live(id)) {
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  const submit = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing || event.keyCode === 229
      || event.repeat || event.ctrlKey || event.shiftKey || event.metaKey || event.altKey) return;
    event.preventDefault();
    void run("review");
  };

  return <Modal title={t("orchestration.devProfileOpen")} returnFocus={opener} testId="fleet-dev-modal"
    initialFocus='[data-testid="fleet-dev-name"]' onCancel={leave} closeLabel={t("orchestration.devProfileCancel")}
    footer={<div className="flex flex-wrap gap-2">
      <Button ref={cancel} data-testid="fleet-dev-close" disabled={busy === "save" || library.saving} onClick={leave}>
        {t("orchestration.devProfileCancel")}
      </Button>
      {library.open ? library.actions : view ? <>
        <Button data-testid="fleet-dev-back" disabled={!!busy} busy={busy === "dismiss"} onClick={() => void run("dismiss")}>
          {t("orchestration.devProfileBack")}
        </Button>
        <Button data-testid="fleet-dev-save" variant="primary" disabled={!!busy || !approved || expired} busy={busy === "save"}
          onClick={() => void run("save")}>
          {t(original ? "orchestration.devProfileSaveCopy" : "orchestration.devProfileSave")}
        </Button>
      </> : <>
        {editing && !original && !busy && library.launch}
        <Button data-testid="fleet-dev-history" disabled={!!busy} busy={busy === "list"} onClick={() => void run("list")}>
          {t("orchestration.devProfileHistory")}
        </Button>
        {(page || original || saved) && <Button data-testid="fleet-dev-new" disabled={!!busy} onClick={reset}>
          {t("orchestration.devProfileNew")}
        </Button>}
        {page?.more && <Button data-testid="fleet-dev-next" disabled={!!busy} busy={busy === "next"} onClick={() => void run("next")}>
          {t("orchestration.devProfileMore")}
        </Button>}
        {page && <Button data-testid="fleet-dev-get" variant="primary" disabled={!item || !!busy} busy={busy === "get"}
          onClick={() => void run("get")}>{t("orchestration.devProfileGet")}</Button>}
        {editing && <Button data-testid="fleet-dev-review" variant="primary" disabled={!!busy} busy={busy === "review"}
          onClick={() => void run("review")}>
          {t(original ? "orchestration.devProfileCopy" : "orchestration.devProfileReview")}
        </Button>}
      </>}
    </div>}>
    {library.open ? library.body : <div className="space-y-3 break-words text-xs">
      <p data-testid="fleet-dev-scope">{t("orchestration.devProfileScope")}</p>
      {busy && <p role="status">{t("orchestration.devProfilePending")}</p>}
      {issue && <p role="alert" data-testid="fleet-dev-error">{t(issues[issue])}</p>}
      {unknown && <p role="alert" data-testid="fleet-dev-uncertain">
        {t("orchestration.devProfileUnknown", { operation: unknown })}</p>}
      {original && <section data-testid="fleet-dev-original">
        <h3 className="font-medium">{t("orchestration.devProfileSource")}</h3>
        <p>{original.entry.name}</p><p dir="ltr">{original.entry.address}</p>
        <p>{t("orchestration.devProfileCopyRules")}</p>
      </section>}
      {editing && <>
        <label className="block">{t("orchestration.devProfileLabel")}
          <input ref={label} data-testid="fleet-dev-name" className="taomni-input w-full" autoComplete="off" value={name}
            aria-describedby={hint} aria-invalid={issue === "invalid" && badName} disabled={!!busy} maxLength={40}
            onChange={(e) => { setName(e.target.value); setIssue(undefined); }} onKeyDown={submit} />
        </label>
        <p id={hint}>{t("orchestration.devProfileRules")}</p>
        <label className="block">{t("orchestration.devProfilePort")}
          <input ref={number} data-testid="fleet-dev-port" className="taomni-input w-full" autoComplete="off"
            dir="ltr" inputMode="numeric" maxLength={5} value={port} aria-describedby={hint + "-port"}
            aria-invalid={issue === "invalid" && badPort} disabled={!!busy || !!original}
            onChange={(e) => { setPort(e.target.value); setIssue(undefined); }} onKeyDown={submit} />
        </label>
        <p id={hint + "-port"}>{t("orchestration.devProfilePortRules")}</p>
      </>}
      {page && <>
        <p>{t("orchestration.devProfileIntro")}</p>
        {!page.items.length ? <p data-testid="fleet-dev-empty">{t("orchestration.devProfileEmpty")}</p>
          : <label className="block">{t("orchestration.devProfileChoice")}
            <select ref={choice} data-testid="fleet-dev-choice" className="taomni-select w-full" disabled={!!busy}
              value={selected} onChange={(e) => setSelected(e.target.value)}>
              <option value="">{t("orchestration.devProfileChoice")}</option>
              {page.items.map((row) => <option key={row.operationId} value={row.operationId} disabled={row.status !== "matches"}>
                {row.status === "matches" ? row.name + " · " + format(row.authorizedAtMs)
                  : t("orchestration.devProfileMissing", { time: format(row.authorizedAtMs) })}
              </option>)}
            </select>
          </label>}
      </>}
      {view && !expired && <>
        <div data-testid="fleet-dev-preview" className="rounded border border-[var(--taomni-card-border)] p-2">
          <p>{t("orchestration.devProfilePrompt", { time: format(view.expiresAtMs) })}</p>
          <p className="font-medium">{view.entry.name}</p>
          <p dir="ltr">{view.entry.address}</p>
          <p>{t("orchestration.devProfileReceipt", { operation: view.operationId })}</p>
        </div>
        <label className="flex items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="fleet-dev-consent" disabled={!!busy}
            checked={approved} onChange={(e) => setApproved(e.target.checked)} />
          {t("orchestration.devProfileApprove")}
        </label>
      </>}
      {saved && <div role="status" data-testid="fleet-dev-receipt">
        <p>{t("orchestration.devProfileSaved")}</p><p>{saved.entry.name}</p><p dir="ltr">{saved.entry.address}</p>
        <p>{t("orchestration.devProfileReceipt", { operation: saved.operationId })}</p>
      </div>}
    </div>}
  </Modal>;
}
