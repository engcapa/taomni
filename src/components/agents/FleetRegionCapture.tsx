import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { clearOcr, verifyOcr, type OcrBinding, type OcrText, type RegionRect } from "../../lib/orchestration/localOcr";
import {
  captureRegion, listScreens, readRegion, type Display, type RegionImage, type ScreenReview,
} from "../../lib/orchestration/localRegion";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { FleetRegionSelection } from "./FleetRegionSelection";

interface Props {
  generation: string;
  disabled: boolean;
  epoch: number;
  setBusy: (busy: boolean) => void;
}
interface Job extends OcrBinding {
  controller: AbortController;
  expiry?: number;
  timer?: number;
  visible?: boolean;
}
type Notice = "regionExpired" | "regionCancelled" | "regionFailed";
type Stage = "listing" | "select" | "confirm" | "capture" | "preview" | "confirmText" | "read" | "text";

export function FleetRegionCapture(props: Props) {
  const subscription = fleet((s) => s.generation === props.generation && s.connected && s.windowLabel === "main"
    && s.capabilities.includes("capture.screenshot") && s.capabilities.includes("ocr.recognize") && s.subscriptionId);
  if (!subscription) return null;
  return <Review key={subscription} {...props} subscription={subscription} />;
}

function Review({ generation, subscription, epoch, disabled, setBusy }: Props & { subscription: string }) {
  const t = useT();
  const [stage, setStage] = useState<Stage>();
  const [notice, setNotice] = useState<Notice>();
  const [info, setInfo] = useState<ScreenReview>();
  const [image, setImage] = useState<RegionImage>();
  const [text, setText] = useState<OcrText>();
  const job = useRef<Job | undefined>(undefined);
  const trigger = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);
  const section = useRef<HTMLElement>(null);

  function current(item: Job) {
    const auth = vault.getState();
    const state = fleet.getState();
    return job.current === item && !item.controller.signal.aborted && auth.securityEpoch === epoch
      && auth.state === "unlocked" && !auth.transitionPending && !auth.requiresUnlock
      && state.subscriptionId === subscription && state.generation === generation && state.connected
      && state.windowLabel === "main" && state.capabilities.includes("capture.screenshot")
      && state.capabilities.includes("ocr.recognize");
  }

  function cancel() {
    const item = job.current;
    if (!item) return;
    job.current = undefined;
    item.controller.abort();
    window.clearTimeout(item.expiry);
    window.clearTimeout(item.timer);
    setBusy(false);
    void clearOcr(item).catch(() => {});
  }

  function reset(reason?: Notice) {
    restore.current = reason === "regionCancelled" || !reason || !!section.current?.contains(document.activeElement);
    cancel();
    setStage(undefined);
    setNotice(reason);
    setInfo(undefined);
    setImage(undefined);
    setText(undefined);
  }

  useLayoutEffect(() => {
    const hide = () => {
      if (job.current && document.hidden) reset("regionCancelled");
    };
    document.addEventListener("visibilitychange", hide);
    return () => {
      document.removeEventListener("visibilitychange", hide);
      cancel();
    };
  }, []);

  useLayoutEffect(() => {
    if (disabled && job.current) reset("regionCancelled");
  }, [disabled]);

  useLayoutEffect(() => {
    if (["listing", "capture", "preview", "read", "text"].includes(stage ?? "")) stop.current?.focus();
    if (!stage && restore.current) {
      restore.current = false;
      trigger.current?.focus();
    }
  }, [stage, notice]);

  function monitor(item: Job, review: ScreenReview) {
    item.timer = window.setTimeout(async () => {
      if (!current(item)) return;
      const visible = !!item.visible;
      try {
        await verifyOcr(item, review, visible);
        if (current(item)) monitor(item, review);
      } catch {
        if (!current(item)) return;
        // An earlier poll can race the one-use reveal. Confirm the new
        // phase immediately before treating the mismatch as revocation.
        if (!visible && item.visible) {
          try {
            await verifyOcr(item, review, true);
            if (current(item)) monitor(item, review);
            return;
          } catch {
            if (!current(item)) return;
          }
        }
        reset(Date.now() >= review.expiresAtMs ? "regionExpired" : "regionFailed");
      }
    }, 2000);
  }

  async function open() {
    if (job.current || disabled || document.hidden) return;
    const item: Job = { generation, context: crypto.randomUUID(), controller: new AbortController() };
    job.current = item;
    setBusy(true);
    setStage("listing");
    setNotice(undefined);
    try {
      const review = await listScreens(item, subscription, item.controller.signal);
      if (!current(item)) return;
      item.expiry = window.setTimeout(() => {
        if (current(item)) reset("regionExpired");
      }, Math.max(0, review.expiresAtMs - Date.now()));
      setInfo(review);
      setStage("select");
    } catch {
      if (current(item)) reset("regionFailed");
    } finally {
      // A late native inventory may have acquired a ticket after dismissal.
      if (!current(item)) void clearOcr(item).catch(() => {});
    }
  }

  async function capture(display: Display, area: RegionRect, label: string) {
    const item = job.current;
    if (!item || !info || !current(item) || stage !== "select" || disabled) return;
    setStage("confirm");
    try {
      const signal = item.controller.signal;
      const accepted = await confirmAppDialog({
        title: t("orchestration.regionConfirm"),
        message: t("orchestration.regionDetails", { label, ...area }),
        danger: true, signal, confirmLabel: t("orchestration.regionTake"),
      });
      if (!current(item)) return;
      if (!accepted || document.hidden) return reset("regionCancelled");
      if (Date.now() >= info.expiresAtMs) return reset("regionExpired");
      setStage("capture");
      const pixels = await captureRegion(item, info, display.display, area, signal);
      if (!current(item)) return;
      setImage(pixels);
      setStage("preview");
      monitor(item, info);
    } catch {
      if (current(item)) reset("regionFailed");
    }
  }

  async function recognize() {
    const item = job.current;
    if (!item || !info || !image || !current(item) || disabled || stage !== "preview") return;
    setStage("confirmText");
    try {
      const signal = item.controller.signal;
      const accepted = await confirmAppDialog({
        title: t("orchestration.privateOcrTitleConfirm"), danger: true, signal,
        message: t("orchestration.regionReadDetails", { width: image.region.width, height: image.region.height,
          bytes: image.bytes, digest: image.digest, version: info.version }),
        confirmLabel: t("orchestration.privateOcrRun"),
      });
      if (!current(item)) return;
      if (!accepted || document.hidden) return reset("regionCancelled");
      if (Date.now() >= info.expiresAtMs) return reset("regionExpired");
      setStage("read");
      setImage(undefined);
      const result = await readRegion(item, info, image, signal);
      if (!current(item)) return;
      if (Date.now() >= info.expiresAtMs) return reset("regionExpired");
      item.visible = true;
      setText(result);
      setStage("text");
    } catch {
      if (current(item)) reset("regionFailed");
    }
  }

  return <section ref={section} className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3"
    onKeyDown={(event) => {
      if (!stage || event.key !== "Escape") return;
      event.stopPropagation();
      if (event.nativeEvent.isComposing || event.keyCode === 229 || event.defaultPrevented || event.repeat) return;
      event.preventDefault();
      reset("regionCancelled");
    }}>
    <h3 className="font-medium">{t("orchestration.regionTitle")}</h3>
    <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-region-scope">{t("orchestration.regionScope")}</p>
    <Button ref={trigger} data-testid="fleet-region-open" onClick={() => void open()} disabled={disabled || !!stage}>
      {t("orchestration.regionOpen")}
    </Button>
    {info && (stage === "select" || stage === "confirm") &&
      <FleetRegionSelection info={info} disabled={disabled || stage !== "select"}
        select={(target, area, label) => void capture(target, area, label)} />}
    {stage === "listing" && <p role="status">{t("orchestration.regionListing")}</p>}
    {stage === "capture" && <p role="status">{t("orchestration.regionCapturing")}</p>}
    {stage === "read" && <p role="status">{t("orchestration.privateOcrWorking")}</p>}
    {image && <div className="space-y-2" data-testid="fleet-region-result">
      <p>{t("orchestration.regionPreview", { ...image.region })}</p>
      <img alt={t("orchestration.regionImage")} draggable={false} onContextMenu={(event) => event.preventDefault()}
        onError={() => { if (job.current?.context === image.context) reset("regionFailed"); }}
        className="max-h-56 max-w-full select-none object-contain" src={"data:image/png;base64," + image.png} />
      <Button data-testid="fleet-region-read" disabled={disabled || stage !== "preview"} onClick={() => void recognize()}>
        {t("orchestration.regionRead")}
      </Button>
    </div>}
    {text && <div className="space-y-1">
      <p role="status">{t("orchestration.privateOcrWarn")}</p>
      {text.omitted && <p>{t("orchestration.privateOcrOmitted")}</p>}
      {text.lines.length === 0 ? <p>{t("orchestration.privateOcrEmpty")}</p> :
        <div className="max-h-48 select-text overflow-y-auto whitespace-pre-wrap break-all" tabIndex={0}
          dir="auto" data-testid="fleet-region-text">{text.lines.join("\n")}</div>}
    </div>}
    {stage && <Button ref={stop} data-testid="fleet-region-clear" onClick={() => reset("regionCancelled")}>
      {t(stage === "text" || stage === "preview" ? "orchestration.regionClear" : "orchestration.regionCancel")}
    </Button>}
    {notice && <p data-testid="fleet-region-notice" role={notice === "regionFailed" ? "alert" : "status"}>
      {t(`orchestration.${notice}`)}
    </p>}
  </section>;
}
