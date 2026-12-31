import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { mobileListStatus, type MobilePairedDevice, type OrchestrationRun } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";

interface Props {
  generation: string;
  subscriptionId: string | null;
  epoch: number;
  run: OrchestrationRun;
  busy: boolean;
  clearProblem: () => void;
  submit: <T>(command: string, params: Record<string, unknown>, format: (data: T) => string, current: () => boolean) => Promise<void>;
}

function authorized(devices: MobilePairedDevice[]) {
  const seen = new Set<string>();
  const ambiguous = new Set<string>();
  for (const device of devices) {
    if (seen.has(device.id)) ambiguous.add(device.id);
    seen.add(device.id);
  }
  return devices.filter((device) => device.capabilities?.observe === true && device.capabilities.operate === true
    && typeof device.id === "string" && device.id.trim() && !ambiguous.has(device.id)
    && typeof device.label === "string" && device.label.trim());
}

function DeviceField({ devices, value, onChange, disabled }: {
  devices: MobilePairedDevice[];
  value: string;
  onChange: (id: string) => void;
  disabled: boolean;
}) {
  const t = useT();
  const label = t("orchestration.offerDevice");
  const options = [{ value: "", label: t("orchestration.chooseDevice") },
    ...devices.map((device) => ({ value: device.id, label: device.label }))];
  if (options.length > 12) {
    return <div className="space-y-1">
      <span>{label}</span>
      <ThemedSelect label={label} value={value} options={options} onChange={onChange}
        testId="fleet-transfer-device" className="w-full" disabled={disabled} />
    </div>;
  }
  return <label className="block space-y-1">
    <span>{label}</span>
    <select className="taomni-input w-full" data-testid="fleet-transfer-device" value={value}
      disabled={disabled} onChange={(e) => onChange(e.target.value)}>
      {options.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
    </select>
  </label>;
}

type Receipt = NonNullable<OrchestrationRun["mobileHandover"]>;

function receiptState(state: string) {
  switch (state) {
    case "pending": return "orchestration.phonePending";
    case "revoked": return "orchestration.phoneRevoked";
    case "accepted": return "orchestration.phoneAccepted";
    case "rejected": return "orchestration.phoneDeclined";
    case "expired": return "orchestration.phoneExpired";
    default: return "orchestration.phoneUnconfirmed";
  }
}

function sameOffer(active: Receipt, next?: Receipt | null) {
  return next && active.id === next.id && active.deviceId === next.deviceId && active.targetDir === next.targetDir
    && active.expires === next.expires && next.state === "pending" && next.direction === "mobile";
}

export function FleetMobileOffer({ generation, subscriptionId, epoch, run, busy, submit, clearProblem }: Props) {
  const t = useT();
  const mounted = useRef(true);
  const [selected, setSelected] = useState("");
  const [devices, setDevices] = useState<MobilePairedDevice[]>([]);
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState(false);
  const receipt = run.mobileHandover?.direction === "mobile" ? run.mobileHandover : undefined;
  const pending = receipt?.state === "pending" ? receipt : undefined;
  const receiptRef = useRef<HTMLParagraphElement>(null);
  const withdrew = useRef<string | undefined>(undefined);
  const [reload, setReload] = useState(0);
  const [clock, setClock] = useState(Date.now);
  const expired = pending && pending.expires <= clock;

  function current() {
    const fleet = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    return mounted.current && fleet.generation === generation && fleet.connected && fleet.windowLabel === "main"
      && !!subscriptionId && fleet.subscriptionId === subscriptionId && fleet.capabilities.includes("run.tools")
      && fleet.runs.some((item) => item.id === run.id && item.projectId === run.projectId && item.state === run.state)
      && vault.securityEpoch === epoch && !vault.transitionPending && !vault.requiresUnlock && vault.state !== "locked";
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  useEffect(() => {
    if (!pending) return;
    const remaining = pending.expires - Date.now();
    const timer = window.setTimeout(() => setClock(Date.now()), Math.max(0, remaining));
    return () => window.clearTimeout(timer);
  }, [pending?.id, pending?.expires]);

  useLayoutEffect(() => {
    if (busy || !receipt || withdrew.current !== receipt.id || pending) return;
    withdrew.current = undefined;
    receiptRef.current?.focus();
  }, [busy, receipt, pending]);

  useLayoutEffect(() => {
    let active = true;
    setSelected("");
    setLoading(true);
    setDevices([]);
    setFailed(false);
    void mobileListStatus().then((response) => {
      if (active) setDevices(authorized(response.devices));
    }).catch(() => {
      if (active) setFailed(true);
    }).finally(() => {
      if (active) setLoading(false);
    });
    return () => { active = false; };
  }, [subscriptionId, reload]);

  function offer() {
    if (!current() || busy || loading || !devices.some((item) => item.id === selected)
      || useOrchestrationStore.getState().runs.find((item) => item.id === run.id)?.mobileHandover?.state === "pending") return;
    void submit<{ id: string }>("handover.decide", {
      decision: "offer", deviceId: selected, runId: run.id, targetDir: run.projectId,
    }, (r) => {
      if (typeof r?.id !== "string" || !r.id) throw new Error("Missing phone invitation");
      return t("orchestration.receipt", { id: r.id });
    }, current);
  }

  function withdraw() {
    if (!current() || busy || !pending?.deviceId || pending.expires <= Date.now()) return;
    const active = () => current() && Boolean(sameOffer(pending,
      useOrchestrationStore.getState().runs.find((item) => item.id === run.id)?.mobileHandover));
    if (!active()) return;
    withdrew.current = pending.id;
    void submit<Receipt & { runId: string }>("handover.decide", {
      decision: "withdraw", id: pending.id, deviceId: pending.deviceId, runId: run.id, targetDir: pending.targetDir,
    }, (r) => {
      if (r?.id !== pending.id || r.runId !== run.id || r.direction !== "mobile" || r.state !== "revoked") {
        throw new Error("Phone invitation changed");
      }
      setSelected("");
      return t("orchestration.phoneWithdrawn");
    }, active);
  }

  return <div className="space-y-1">
    <DeviceField devices={devices} value={selected} disabled={busy || loading || !!pending} onChange={setSelected} />
    {failed && <p role="alert">{t("orchestration.readFailure")}</p>}
    <div className="flex flex-wrap gap-2">
      <Button data-testid="fleet-transfer-offer" disabled={busy || loading || !devices.some((d) => d.id === selected)
        || run.mobileHandover?.state === "pending"} onClick={offer}>{t("orchestration.offerTransfer")}</Button>
      {pending && !expired && pending.deviceId && <Button data-testid="fleet-transfer-withdraw"
        disabled={busy} onClick={withdraw}>{t("orchestration.phoneWithdraw")}</Button>}
      <Button data-testid="fleet-transfer-refresh" disabled={busy || loading}
        onClick={() => {
          if (!current()) return;
          clearProblem();
          setSelected("");
          setLoading(true);
          void useOrchestrationStore.getState().refresh().then(() => {
            // A new subscription already restarts the list effect.
            if (current()) setReload((value) => value + 1);
          });
        }}>{t("orchestration.phoneRefresh")}</Button>
    </div>
    {receipt && <p role="status" tabIndex={-1} ref={receiptRef} data-testid="fleet-transfer-receipt">
      {t("orchestration.mobileTransferReceipt", { id: receipt.id, state: t(receiptState(expired ? "expired" : receipt.state)) })}
    </p>}
  </div>;
}
