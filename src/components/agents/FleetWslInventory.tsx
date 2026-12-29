import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { cancelWsl, listWsl, wslPreview, type WslReview } from "../../lib/orchestration/wslInventory";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

type Status = "wslCancelled" | "wslExpired" | "wslUnavailable";
interface Props {
  generation: string;
  disabled: boolean;
}

export function FleetWslInventory(props: Props) {
  const epoch = vault((state) => state.securityEpoch);
  const unlocked = vault((state) => state.state === "unlocked" && !state.transitionPending && !state.requiresUnlock);
  const enabled = fleet((state) => state.connected && !!state.subscriptionId && state.windowLabel === "main"
    && state.generation === props.generation && state.capabilities.includes("wsl.list"));
  if (!unlocked || !enabled) return null;
  return <Inventory key={epoch} {...props} epoch={epoch} />;
}

function Inventory({ generation, epoch, disabled }: Props & { epoch: number }) {
  const t = useT();
  const [status, setStatus] = useState<Status>();
  const [names, setNames] = useState<string[]>();
  const [reading, setReading] = useState(false);
  const active = useRef(false);
  const serial = useRef(0);
  const expiry = useRef<number | undefined>(undefined);
  const dialog = useRef<AbortController | undefined>(undefined);
  const pending = useRef<WslReview | undefined>(undefined);
  const trigger = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const clear = useRef<HTMLButtonElement>(null);
  const busy = useRef(false);
  const focus = useRef(false);
  function current(ticket: number) {
    const state = fleet.getState();
    const auth = vault.getState();
    return active.current && serial.current === ticket && state.generation === generation
      && !!state.subscriptionId && state.connected && state.windowLabel === "main"
      && state.capabilities.includes("wsl.list") && auth.state === "unlocked" && !auth.requiresUnlock
      && !auth.transitionPending && auth.securityEpoch === epoch;
  }
  function retire() {
    serial.current++;
    window.clearTimeout(expiry.current);
    dialog.current?.abort();
    dialog.current = undefined;
    const old = pending.current;
    pending.current = undefined;
    if (old) void cancelWsl(old).catch(() => {});
    busy.current = false;
  }
  function reset(notice?: Status) {
    const ownsFocus = document.activeElement === stop.current || document.activeElement === clear.current;
    retire();
    setReading(false);
    setNames(undefined);
    setStatus(notice);
    focus.current = ownsFocus || notice !== "wslExpired";
  }
  useLayoutEffect(() => {
    active.current = true;
    return () => { active.current = false; retire(); };
  }, []);
  useLayoutEffect(() => {
    if (reading) stop.current?.focus();
    else if (names) clear.current?.focus();
    else if (focus.current) {
      focus.current = false;
      trigger.current?.focus();
    }
  }, [reading, names, status]);

  async function start() {
    if (busy.current || disabled || !active.current) return;
    const ticket = ++serial.current;
    busy.current = true;
    setReading(true);
    setStatus(undefined);
    try {
      const plan = await wslPreview(generation);
      if (!current(ticket)) {
        await cancelWsl(plan).catch(() => {});
        return;
      }
      pending.current = plan;
      expiry.current = window.setTimeout(() => {
        if (current(ticket)) reset("wslExpired");
      }, Math.max(0, plan.expiresAtMs - Date.now()));
      const controller = new AbortController();
      dialog.current = controller;
      const answer = await confirmAppDialog({
        title: t("orchestration.wslConfirmTitle"),
        confirmLabel: t("orchestration.wslConfirm"),
        message: t("orchestration.wslConsent"),
        danger: true,
        signal: controller.signal,
      });
      if (!current(ticket) || controller.signal.aborted) return;
      dialog.current = undefined;
      if (!answer) return reset("wslCancelled");
      if (Date.now() >= plan.expiresAtMs) return reset("wslExpired");
      const next = await listWsl(plan);
      if (!current(ticket)) return;
      pending.current = undefined;
      setNames(next);
      setReading(false);
      busy.current = false;
    } catch {
      if (current(ticket)) reset("wslUnavailable");
    }
  }

  return <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
    <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.wslTitle")}</h3>
    <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-wsl-scope">{t("orchestration.wslDescription")}</p>
    <div className="flex flex-wrap items-center gap-2">
      <Button data-testid="fleet-wsl-review" ref={trigger} disabled={disabled || reading || !!names}
        onClick={() => void start()}>{t("orchestration.wslReview")}</Button>
      {reading && <Button data-testid="fleet-wsl-cancel" ref={stop} onClick={() => reset("wslCancelled")}>
        {t("orchestration.wslCancel")}
      </Button>}
      {names && <Button data-testid="fleet-wsl-clear" ref={clear} onClick={() => reset()}>
        {t("orchestration.wslClear")}
      </Button>}
    </div>
    {reading && <p role="status">{t("orchestration.wslReading")}</p>}
    {status && <p data-testid="fleet-wsl-status" className="select-text" role="status">{t(`orchestration.${status}`)}</p>}
    {names && <div data-testid="fleet-wsl-names" className="select-text break-all" aria-live="polite">
      {names.length === 0 ? <p>{t("orchestration.wslEmpty")}</p> :
        <ul className="taomni-mono space-y-1">{names.map((name) => <li key={name}><bdi>{name}</bdi></li>)}</ul>}
    </div>}
  </section>;
}
