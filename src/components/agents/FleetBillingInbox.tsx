import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { dismissBillingBatch, type BatchSummary } from "../../lib/orchestration/billingBatch";
import { applyPage, billingSources, reviewPage, type PageReview, type Source } from "../../lib/orchestration/billingInbox";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";
import { useUsageOwner } from "./useUsageOwner";
import { FleetBillingDelivery } from "./FleetBillingDelivery";
import { BatchDetails } from "./FleetBillingBatch";

type Job = "sources" | "review" | "apply" | "dismiss";
type Feedback = "inboxWaiting" | "batchCancelled" | "batchExpired" | "inboxFailed" | "inboxUncertain" | "batchDiscardFailed"
  | "deliveryStopped" | "deliveryFailed" | "deliveryExpired";

interface Props {
  generation: string;
  owned: () => boolean;
  onClose: () => void;
}

function Accounts({ sources, selected, choose, disabled }: {
  sources: Source[];
  selected: string;
  choose: (ref: string) => void;
  disabled: boolean;
}) {
  const t = useT();
  const label = t("orchestration.inboxSource");
  const options = [{ value: "", label: t("orchestration.inboxChoose") },
    ...sources.map((s) => ({ value: s.sourceRef, label: s.provider + " · " + s.accountAlias }))];
  return options.length > 12 ? <div className="min-w-0">
    <p>{label}</p>
    <ThemedSelect label={label} className="w-full" testId="usage-inbox-source" value={selected}
      options={options} onChange={choose} disabled={disabled} />
  </div> : <label className="block">{label}
    <select className="taomni-input w-full" data-testid="usage-inbox-source"
      value={selected} disabled={disabled} onChange={(e) => choose(e.target.value)}>
      {options.map((row) => <option key={row.value} value={row.value}>{row.label}</option>)}
    </select>
  </label>;
}

function Checkpoint({ source }: { source: Source }) {
  const t = useT();
  const sequence = (BigInt(source.sequence) + 1n).toString().padStart(16, "0");
  return <div data-testid="usage-inbox-head" className="space-y-1 break-all tabular-nums">
    <p>{source.sequence === "0" ? t("orchestration.inboxFirst") : t("orchestration.inboxHead", { sequence: source.sequence })}</p>
    {source.sequence !== "0" && <p className="font-mono">SHA-256 {source.headSha256}</p>}
    <p>{t("orchestration.inboxFile")} · <span className="font-mono">{source.provider}-{source.accountAlias}-{sequence}.jsonl</span></p>
  </div>;
}

export function FleetBillingInbox({ generation, owned, onClose }: Props) {
  const t = useT();
  const epoch = useVaultStore((s) => s.securityEpoch);
  const channel = useUsageOwner(generation, epoch, "billing.delivery");
  const delivery = !!channel.key;
  const [receiving, setReceiving] = useState<string | null>(null);
  const deliveryButton = useRef<HTMLButtonElement>(null);
  const restoreDelivery = useRef(false);
  const [sources, setSources] = useState<Source[]>();
  const [blocked, setBlocked] = useState(0);
  const [selected, setSelected] = useState("");
  const [view, setView] = useState<PageReview>();
  const [saved, setSaved] = useState<BatchSummary>();
  const [agreed, setAgreed] = useState(false);
  const [busy, setBusy] = useState<Job>();
  const [notice, setNotice] = useState<Feedback>();
  const target = sources?.find((s) => s.sourceRef === selected);
  const active = useRef(false);
  const revision = useRef(0);
  const pending = useRef<Job | null>(null);
  const outstanding = useRef<PageReview | null>(null);
  const close = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const review = useRef<HTMLButtonElement>(null);

  function live(ticket: number) {
    const vault = useVaultStore.getState();
    const owner = useOrchestrationStore.getState();
    return owned() && active.current && revision.current === ticket && vault.securityEpoch === epoch && !vault.transitionPending
      && !vault.requiresUnlock && vault.state !== "locked" && owner.connected && owner.windowLabel === "main"
      && owner.generation === generation && owner.capabilities.includes("billing.inbox") && owner.capabilities.includes("usage-ledger");
  }

  useLayoutEffect(() => {
    active.current = true;
    close.current?.focus();
    const ticket = ++revision.current;
    queueMicrotask(() => { if (live(ticket)) void perform("sources"); });
    return () => {
      active.current = false;
      revision.current++;
      if (outstanding.current && !pending.current) void dismissBillingBatch(outstanding.current).catch(() => {});
      outstanding.current = null;
    };
  }, []);
  useLayoutEffect(() => {
    if (receiving && receiving !== channel.key) {
      setReceiving(null);
      setNotice("deliveryFailed");
      return;
    }
    if (busy || receiving) return;
    if (restoreDelivery.current) {
      restoreDelivery.current = false;
      (deliveryButton.current ?? close.current)?.focus({ preventScroll: true });
      return;
    }
    const node = view ? cancel.current : review.current ?? close.current;
    if (node?.isConnected && node.ownerDocument.activeElement === node.ownerDocument.body) node.focus({ preventScroll: true });
  }, [busy, view, notice, receiving, channel.key]);

  useEffect(() => {
    if (!view) return;
    const ticket = revision.current;
    const timer = setTimeout(() => {
      if (!live(ticket) || pending.current) return;
      outstanding.current = null;
      setView(undefined);
      setAgreed(false);
      setNotice("batchExpired");
    }, Math.max(0, view.expiresAtMs - Date.now()));
    return () => clearTimeout(timer);
  }, [view]);

  function select(ref: string) {
    if (pending.current || view) return;
    setSelected(ref);
    setSaved(undefined);
    setNotice(undefined);
    setAgreed(false);
  }

  function clearSources() {
    setSources(undefined);
    setSelected("");
    setBlocked(0);
  }

  async function perform(job: Job) {
    if (pending.current || !live(revision.current)) return;
    if (job !== "sources" && !target) return;
    if (!!view !== (job === "dismiss" || job === "apply") || (job === "apply" && !agreed)) return;
    const ticket = ++revision.current;
    pending.current = job;
    setBusy(job);
    setAgreed(false);
    setNotice(undefined);
    setSaved(undefined);
    try {
      if (job === "sources") {
        clearSources();
        const list = await billingSources(generation);
        if (!live(ticket)) return;
        setSources(list.items);
        setBlocked(list.blocked);
      } else if (target && job === "review") {
        const result = await reviewPage(generation, target);
        if (!live(ticket)) {
          if (result) void dismissBillingBatch(result).catch(() => {});
          return;
        }
        if (result) {
          outstanding.current = result;
          setView(result);
        } else setNotice("inboxWaiting");
      } else if (target && view && job === "apply") {
        const receipt = await applyPage(generation, target, view);
        if (!live(ticket)) return;
        setSaved(receipt.summary);
        setSources((rows) => rows?.map((s) => s.sourceRef === target.sourceRef ? receipt.next : s));
      } else if (view && job === "dismiss") {
        await dismissBillingBatch(view);
        if (live(ticket)) setNotice("batchCancelled");
      }
    } catch {
      if (!live(ticket)) return;
      if (job === "apply" || job === "sources") clearSources();
      setNotice(job === "apply" ? "inboxUncertain" : job === "dismiss" ? "batchDiscardFailed" : "inboxFailed");
    } finally {
      if (live(ticket)) {
        if (job !== "review") {
          outstanding.current = null;
          setView(undefined);
        }
        pending.current = null;
        setBusy(undefined);
      }
    }
  }

  if (receiving && receiving === channel.key && target) return <FleetBillingDelivery generation={generation}
    source={target} owned={channel.current} onExit={(result) => {
    if (!channel.current()) return;
    restoreDelivery.current = true;
    setReceiving(null);
    if (typeof result !== "string") {
      setSaved(result.summary);
      setSources((rows) => rows?.map((row) => row.sourceRef === target.sourceRef ? result.next : row));
    } else if (result === "uncertain") {
      clearSources();
      setNotice("inboxUncertain");
    } else if (result !== "back") {
      setNotice(result === "expired" ? "deliveryExpired" : result === "stopped" ? "deliveryStopped" : "deliveryFailed");
    }
  }} />;

  return <section data-testid="usage-inbox" className="space-y-2 break-words text-xs">
    <p>{t("orchestration.inboxHint")}</p>
    {!!blocked && <p role="alert">{t("orchestration.inboxBlocked", { count: blocked })}</p>}
    {sources && !sources.length && !blocked && <p role="status">{t("orchestration.inboxEmpty")}</p>}
    {!!sources?.length && <Accounts sources={sources} selected={selected} choose={select} disabled={!!busy || !!view} />}
    {target && <Checkpoint source={target} />}
    {notice && <p data-testid="usage-inbox-notice" role={["inboxWaiting", "batchCancelled", "deliveryStopped"].includes(notice) ? "status" : "alert"}>
      {t(`orchestration.${notice}` as const)}
    </p>}
    {saved && target && <>
      <p data-testid="usage-inbox-saved" role="status">{t("orchestration.inboxApplied", { sequence: target.sequence })}</p>
      <BatchDetails summary={saved} applied />
    </>}
    {view && <>
      <div data-testid="usage-inbox-page" className="break-all tabular-nums">
        <p>{t("orchestration.inboxReady", { sequence: view.next.sequence, time: new Date(view.next.issuedAtMs).toISOString() })}</p>
        <p className="font-mono">SHA-256 {view.next.headSha256}</p>
        <p>{t("orchestration.batchExpires", { time: new Date(view.expiresAtMs).toISOString() })}</p>
      </div>
      <BatchDetails summary={view.summary} applied={false} />
      <label className="flex min-h-6 items-center gap-2">
        <input data-testid="usage-inbox-consent" className="taomni-checkbox" type="checkbox" disabled={!!busy}
          checked={agreed} onChange={(event) => setAgreed(event.target.checked)} />
        {t("orchestration.inboxConsent")}
      </label>
    </>}
    <div className="flex flex-wrap gap-2">
      {view ? <>
        <Button key="discard" ref={cancel} data-testid="usage-inbox-discard" disabled={!!busy} busy={busy === "dismiss"}
          onClick={() => void perform("dismiss")}>{t("orchestration.batchCancel")}</Button>
        <Button key="apply" variant="primary" data-testid="usage-inbox-apply" disabled={!agreed || !!busy} busy={busy === "apply"}
          onClick={() => void perform("apply")}>{t("orchestration.inboxApply")}</Button>
      </> : <>
        <Button key="close" ref={close} data-testid="usage-inbox-close" disabled={!!busy} onClick={onClose}>{t("orchestration.batchClose")}</Button>
        <Button key="refresh" data-testid="usage-inbox-refresh" disabled={!!busy} busy={busy === "sources"}
          onClick={() => void perform("sources")}>{t("orchestration.inboxRefresh")}</Button>
        {target && delivery && <Button key="delivery" ref={deliveryButton} data-testid="usage-inbox-delivery"
          disabled={!!busy || Number(target.sequence) === Number.MAX_SAFE_INTEGER}
          onClick={() => {
            if (!channel.current()) return;
            setNotice(undefined);
            setSaved(undefined);
            setReceiving(channel.key);
          }}>
          {t("orchestration.issuerDeliveryTitle")}
        </Button>}
        {target && <Button key="review" ref={review} variant="primary" data-testid="usage-inbox-review" disabled={!!busy} busy={busy === "review"}
          onClick={() => void perform("review")}>{t("orchestration.inboxReview")}</Button>}
      </>}
    </div>
  </section>;
}
