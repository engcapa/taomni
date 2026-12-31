import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  applyDelivery, deliveryStatus, openDelivery, pickupAvailable, reviewDelivery, stopDelivery,
  type DeliveryReview, type DeliveryTarget, type DeliveryWindow,
} from "../../lib/orchestration/billingDelivery";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useUsageOwner } from "./useUsageOwner";
import { BatchDetails } from "./FleetBillingBatch";

type Job = "open" | "status" | "review" | "apply" | "stop";
type Result = "back" | "stopped" | "expired" | "failed" | "uncertain" | Awaited<ReturnType<typeof applyDelivery>>;
interface Props extends DeliveryTarget {
  owned: () => boolean;
  onExit: (result: Result) => void;
}

export function FleetBillingDelivery({ generation, source, owned, onExit }: Props) {
  const t = useT();
  const [target] = useState(() => ({ generation, source }));
  const epoch = useVaultStore((s) => s.securityEpoch);
  const subscription = useOrchestrationStore((s) => s.subscriptionId);
  const [slot, setSlot] = useState<DeliveryWindow>();
  const [preview, setPreview] = useState<DeliveryReview>();
  const pickup = useUsageOwner(generation, epoch, "billing.deliveryPickup");
  const canRequest = !!pickup.key;
  const [options, setOptions] = useState<"pending" | "enabled" | "off" | "error">(canRequest ? "pending" : "off");
  const [pickupKey, setPickupKey] = useState<string | null>(null);
  const automatic = !!pickupKey;
  const [armed, setArmed] = useState(false);
  const [consent, setConsent] = useState(false);
  const [job, setJob] = useState<Job>();
  const current = useRef<DeliveryWindow | null>(null);
  const pending = useRef<Job | null>(null);
  const active = useRef(false);
  const serial = useRef(0);
  const back = useRef<HTMLButtonElement>(null);
  const check = useRef<HTMLButtonElement>(null);
  const origin = useRef<Element | null>(null);

  function live(version: number) {
    const vault = useVaultStore.getState();
    const owner = useOrchestrationStore.getState();
    if ((automatic || current.current?.pickup) && (pickupKey !== pickup.key || !pickup.current())) return false;
    return owned() && active.current && version === serial.current && epoch === vault.securityEpoch
      && vault.state !== "locked" && !vault.transitionPending && !vault.requiresUnlock
      && owner.subscriptionId === subscription && owner.windowLabel === "main" && owner.connected
      && owner.generation === generation && ["usage-ledger", "billing.inbox", "billing.delivery"]
        .every((capability) => owner.capabilities.includes(capability));
  }

  function release(prior: DeliveryWindow) {
    void stopDelivery(target, prior).catch(() => {});
  }

  function exit(result: Result) {
    if (current.current && pending.current !== "stop") release(current.current);
    current.current = null;
    serial.current++;
    active.current = false;
    onExit(result);
  }

  useLayoutEffect(() => {
    active.current = true;
    back.current?.focus();
    return () => {
      serial.current++;
      active.current = false;
      if (current.current && pending.current !== "stop" && pending.current !== "apply") release(current.current);
      current.current = null;
    };
  }, []);

  useLayoutEffect(() => {
    if (!pickupKey || pickupKey === pickup.key) return;
    if (pending.current === "apply") {
      current.current = null;
      exit("uncertain");
    } else exit("failed");
  }, [pickupKey, pickup.key]);

  useLayoutEffect(() => {
    setOptions(canRequest ? "pending" : "off");
    if (!canRequest || !active.current || !pickup.current()) return;
    const version = serial.current;
    let ended = false;
    void pickupAvailable(target).then((enabled) => {
      if (!ended && pickup.current() && live(version)) setOptions(enabled ? "enabled" : "off");
    }).catch(() => {
      if (!ended && pickup.current() && live(version)) setOptions("error");
    });
    return () => { ended = true; };
  }, [pickup.key]);

  useLayoutEffect(() => {
    const node = back.current;
    if (job || !node || !origin.current) return;
    const doc = node.ownerDocument;
    if (doc.activeElement === doc.body || doc.activeElement === origin.current) node.focus({ preventScroll: true });
    origin.current = null;
  }, [job, slot, preview]);

  async function perform(next: Job, backgroundPoll = false) {
    if (!live(serial.current)) return;
    const cancel = next === "stop";
    if (pending.current && !(cancel && pending.current !== "stop" && pending.current !== "apply")) return;
    if ((next === "open" && (!armed || slot)) || (next === "apply" && (!consent || !preview))) return;
    if (cancel && !slot) return exit("back");
    if (next !== "open" && !slot) return;
    const version = ++serial.current;
    pending.current = next;
    if (!backgroundPoll || check.current?.ownerDocument.activeElement === check.current) {
      origin.current = back.current?.ownerDocument.activeElement ?? null;
    }
    setJob(next);
    try {
      if (next === "open") {
        if (automatic && (!canRequest || options !== "enabled")) return;
        const opened = await openDelivery(target, automatic);
        if (!live(version)) return release(opened);
        current.current = opened;
        setSlot(opened);
        setArmed(false);
      } else if (next === "status" && slot) {
        const progress = await deliveryStatus(target, slot);
        if (!live(version)) return;
        current.current = progress;
        setSlot(progress);
      } else if (next === "review" && slot) {
        const view = await reviewDelivery(target, slot);
        if (!live(version)) return;
        setConsent(false);
        setPreview(view);
      } else if (next === "apply" && slot && preview) {
        setConsent(false);
        const receipt = await applyDelivery(target, slot, preview);
        if (!live(version)) return;
        current.current = null;
        exit(receipt);
      } else if (cancel && slot) {
        await stopDelivery(target, slot);
        if (live(version)) exit("stopped");
      }
    } catch {
      if (live(version)) exit(next === "apply" ? "uncertain" : "failed");
    } finally {
      if (live(version)) {
        pending.current = null;
        setJob(undefined);
      }
    }
  }

  useEffect(() => {
    if (!slot || slot.status !== "listening" || job) return;
    const timer = setTimeout(() => void perform("status", true), 5000);
    return () => clearTimeout(timer);
  }, [slot, job]);

  const deadline = preview?.expiresAtMs ?? slot?.expiresAtMs;
  useEffect(() => {
    if (!deadline) return;
    const timer = setTimeout(() => {
      if (live(serial.current) && pending.current !== "apply" && pending.current !== "stop") exit("expired");
    }, Math.max(0, deadline - Date.now()));
    return () => clearTimeout(timer);
  }, [deadline]);

  return <section data-testid="usage-delivery" className="space-y-2 break-words text-xs" onKeyDown={(event) => {
    if (event.defaultPrevented || event.key !== "Escape" || event.repeat
      || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    event.stopPropagation();
    void perform("stop");
  }}>
    <p className="font-medium">{t("orchestration.issuerDeliveryTitle")}</p>
    <p data-testid="usage-delivery-account" className="break-all tabular-nums">
      {source.provider} · {source.accountAlias} · {t("orchestration.deliverySequence", {
        sequence: (BigInt(source.sequence) + 1n).toString(),
      })}
    </p>
    {!slot && <>
      <p>{t("orchestration.deliveryHint")}</p>
      {options === "pending" && <p role="status">{t("orchestration.pickupChecking")}</p>}
      {options === "error" && <p role="alert">{t("orchestration.pickupUnavailable")}</p>}
      {options === "enabled" && canRequest && <label className="flex min-h-6 items-center gap-2">
        <input data-testid="usage-delivery-auto" className="taomni-checkbox" type="checkbox"
          disabled={!!job} checked={automatic} onChange={(event) => {
            if (!pickup.current()) return;
            setPickupKey(event.target.checked ? pickup.key : null);
            setArmed(false);
          }} />
        {t("orchestration.pickupConsent")}
      </label>}
      <label className="flex min-h-6 items-center gap-2">
        <input data-testid="usage-delivery-enable" className="taomni-checkbox" type="checkbox" disabled={!!job}
          checked={armed} onChange={(event) => setArmed(event.target.checked)} />
        {t("orchestration.deliveryPermission")}
      </label>
    </>}
    {slot && !preview && <>
      <p data-testid="usage-delivery-status" role="status">
        {t(slot.status === "listening" ? "orchestration.deliveryWaiting" : "orchestration.deliveryReceived")}
      </p>
      {slot.status === "listening" && !slot.pickup && <>
        <p>{t("orchestration.deliveryHandoff")}</p>
        <code className="block select-all break-all" data-testid="usage-delivery-challenge">{slot.challenge}</code>
      </>}
    </>}
    {slot?.pickup && <div data-testid="usage-delivery-pickup" className="space-y-1" role="status">
      {slot.pickup.status === "waiting" ? t("orchestration.pickupWaiting") : <>
        <p>{t("orchestration.pickupIssued")}</p>
        <p className="break-all font-mono" data-testid="usage-delivery-digest">SHA-256 {slot.pickup.pageSha256}</p>
      </>}
    </div>}
    {preview && <>
      <p>{t("orchestration.inboxReady", { sequence: preview.next.sequence, time: new Date(preview.next.issuedAtMs).toISOString() })}</p>
      <p className="break-all font-mono" data-testid="usage-delivery-head">SHA-256 {preview.next.headSha256}</p>
      <BatchDetails summary={preview.summary} applied={false} />
    </>}
    {deadline && <p className="tabular-nums">{t(preview ? "orchestration.batchExpires" : "orchestration.deliveryExpires", { time: new Date(deadline).toISOString() })}</p>}
    {preview && <label className="flex min-h-6 items-center gap-2">
      <input data-testid="usage-delivery-consent" className="taomni-checkbox" type="checkbox" disabled={!!job}
        checked={consent} onChange={(event) => setConsent(event.target.checked)} />
      {t("orchestration.inboxConsent")}
    </label>}
    <div className="flex flex-wrap gap-2">
      <Button ref={back} data-testid="usage-delivery-stop" disabled={job === "stop" || job === "apply"}
        busy={job === "stop"} onClick={() => void perform("stop")}>
        {t(slot || job === "open" ? "orchestration.deliveryStop" : "orchestration.deliveryBack")}
      </Button>
      {!slot && <Button key="open" data-testid="usage-delivery-start" variant="primary" disabled={!armed || !!job}
        busy={job === "open"} onClick={() => void perform("open")}>{t("orchestration.deliveryStart")}</Button>}
      {slot?.status === "listening" && <Button key="check" ref={check} data-testid="usage-delivery-check" disabled={!!job}
        busy={job === "status"} onClick={() => void perform("status")}>{t("orchestration.deliveryCheck")}</Button>}
      {slot?.status === "received" && !preview && <Button key="review" data-testid="usage-delivery-review" variant="primary"
        disabled={!!job} busy={job === "review"} onClick={() => void perform("review")}>{t("orchestration.deliveryReview")}</Button>}
      {preview && <Button key="apply" data-testid="usage-delivery-apply" variant="primary" disabled={!consent || !!job}
        busy={job === "apply"} onClick={() => void perform("apply")}>{t("orchestration.inboxApply")}</Button>}
    </div>
  </section>;
}
