import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { validCeiling, type ChargeCeiling } from "../../lib/orchestration/chargeCeiling";
import { usd } from "./budgetPeriod";
import { Button } from "../ui/Button";

type Provider = "claude-code" | "codex";
type Identity = {
  slotRef: string;
  accountAlias: string;
  instanceAlias: string;
  credentialGeneration: string;
  active: boolean;
  modelBroker?: boolean;
  ceiling?: ChargeCeiling | null;
};
type Catalog = {
  generation: string;
  provider: Provider;
  items: Identity[];
  review: string;
  unavailable: number;
  requiresSelection: boolean;
};

function digest(value: unknown): value is string {
  return typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
}

function matches(report: Catalog, generation: string, provider: Provider) {
  if (!report || report.generation !== generation || report.provider !== provider || !digest(report.review)
    || typeof report.requiresSelection !== "boolean" || !Number.isInteger(report.unavailable) || report.unavailable < 0
    || !Array.isArray(report.items) || report.items.length + report.unavailable > 33) return false;
  const known = new Set<string>();
  let active = 0;
  for (const item of report.items) {
    if (!item || !validCeiling(item.ceiling) || (item.ceiling && !item.modelBroker)
      || (item.modelBroker !== undefined && typeof item.modelBroker !== "boolean") || !digest(item.slotRef) || known.has(item.slotRef) || typeof item.active !== "boolean"
      || ![item.accountAlias, item.instanceAlias].every((v) => typeof v === "string" && /^[a-f0-9]{16}$/.test(v))
      || typeof item.credentialGeneration !== "string" || !/^[1-9]\d{0,18}$/.test(item.credentialGeneration)
      || BigInt(item.credentialGeneration) >= (1n << 63n)) return false;
    known.add(item.slotRef);
    if (item.active) active += 1;
  }
  return active <= (report.requiresSelection ? 0 : 1);
}

function sameIdentity(one: Identity, two: Identity) {
  return one.slotRef === two.slotRef && one.accountAlias === two.accountAlias
    && one.ceiling?.requestNanoUsd === two.ceiling?.requestNanoUsd
    && one.ceiling?.requests === two.ceiling?.requests
    && !!one.modelBroker === !!two.modelBroker && one.instanceAlias === two.instanceAlias && one.credentialGeneration === two.credentialGeneration;
}

export function FleetProviderAccounts({ disabled }: { disabled: boolean }) {
  const { generation, connected, capabilities, windowLabel } = useOrchestrationStore();
  const epoch = useVaultStore((state) => state.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.requiresUnlock || s.transitionPending);
  if (locked || !connected || windowLabel !== "main" || !generation || !capabilities.includes("provider.accounts")) return null;
  return <AccountSettings key={JSON.stringify([generation, epoch])} generation={generation} disabled={disabled} />;
}

function AccountSettings({ generation, disabled }: { generation: string; disabled: boolean }) {
  const t = useT();
  const [provider, setProvider] = useState<Provider>("claude-code");
  const [report, setReport] = useState<Catalog>();
  const [selected, setSelected] = useState("");
  const [busy, setBusy] = useState<"list" | "select">();
  const [status, setStatus] = useState<"changed" | "unknown" | "failed">();
  const pending = useRef(false);
  const active = useRef(false);
  const read = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    active.current = true;
    return () => { active.current = false; };
  }, []);
  useEffect(() => {
    if (status && document.activeElement === document.body) read.current?.focus({ preventScroll: true });
  }, [status]);

  const current = report?.items.find((item) => item.active);
  const chosen = report?.items.find((item) => item.slotRef === selected);
  const describe = (item: Identity) => t("orchestration.loginIdentity", {
    alias: item.accountAlias, instance: item.instanceAlias, generation: item.credentialGeneration,
  }) + (item.modelBroker ? " · " + t("orchestration.modelAccount") + " · " + (item.ceiling
    ? t("orchestration.chargeCap", { per: usd(item.ceiling.requestNanoUsd), count: item.ceiling.requests,
      total: usd(item.ceiling.totalNanoUsd) })
    : t("orchestration.chargeUnbounded")) : "");
  const reset = () => {
    setReport(undefined);
    setSelected("");
    setStatus(undefined);
  };
  async function refresh() {
    if (pending.current || disabled) return;
    pending.current = true;
    reset();
    setBusy("list");
    try {
      const reply = await invoke<Catalog>("orchestration_provider_accounts", { request: { generation, provider } });
      if (!active.current) return;
      if (matches(reply, generation, provider)) setReport(reply);
      else setStatus("failed");
    } catch {
      if (active.current) setStatus("failed");
    } finally {
      pending.current = false;
      if (active.current) setBusy(undefined);
    }
  }
  async function change() {
    if (pending.current || disabled || !report || !chosen || chosen.active) return;
    pending.current = true;
    try {
      const confirmed = await confirmAppDialog({
        title: t("orchestration.loginChange"),
        message: t("orchestration.loginDecision", { provider, target: describe(chosen) }),
        confirmLabel: t("orchestration.loginChange"),
        danger: true,
      });
      if (!confirmed || !active.current) return;
      setBusy("select");
      reset();
      const reply = await invoke<Catalog>("orchestration_provider_accounts", {
        request: { generation, provider, activate: { slotRef: chosen.slotRef, review: report.review, confirmed } },
      });
      if (!active.current) return;
      if (matches(reply, generation, provider) && report.review !== reply.review && !reply.requiresSelection
        && reply.items.some((item) => item.active && sameIdentity(chosen, item))) {
        setReport(reply);
        setStatus("changed");
      } else {
        setStatus("unknown");
      }
    } catch {
      if (active.current) setStatus("unknown");
    } finally {
      pending.current = false;
      if (active.current) setBusy(undefined);
    }
  }

  return <fieldset className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3 text-xs"
    disabled={disabled || !!busy} data-testid="fleet-login">
    <legend className="font-medium">{t("orchestration.loginTitle")}</legend>
    <p>{t("orchestration.loginHelp")}</p>
    <label className="block">{t("orchestration.loginProvider")}
      <select className="taomni-input w-full" data-testid="fleet-login-provider" value={provider}
        onChange={(e) => { reset(); setProvider(e.target.value === "codex" ? "codex" : "claude-code"); }}>
        <option value="claude-code">Claude Code</option>
        <option value="codex">Codex</option>
      </select>
    </label>
    <Button ref={read} data-testid="fleet-login-read" busy={busy === "list"} onClick={() => void refresh()}>
      {t("orchestration.loginRead")}
    </Button>
    {report && <>
      <p className="break-all" data-testid="fleet-login-active">{current
        ? t("orchestration.loginCurrent", { target: describe(current) })
        : t(report.requiresSelection ? "orchestration.loginStale" : "orchestration.loginNone")}</p>
      {report.unavailable > 0 && <p role="status">{t("orchestration.loginInvalid", { count: report.unavailable })}</p>}
      {report.items.some((item) => !item.active) && <>
        <label className="block">{t("orchestration.loginTarget")}
          <select data-testid="fleet-login-choice" className="taomni-input w-full" value={selected}
            onChange={(e) => { setSelected(e.target.value); setStatus(undefined); }}>
            <option value="">{t("orchestration.loginChoose")}</option>
            {report.items.filter((item) => !item.active).map((item) => (
              <option key={item.slotRef} value={item.slotRef}>{describe(item)}</option>
            ))}
          </select>
        </label>
        {chosen && <p className="break-all">{describe(chosen)}</p>}
        <Button data-testid="fleet-login-select" disabled={!chosen || chosen.active} onClick={() => void change()}>
          {t("orchestration.loginChange")}
        </Button>
      </>}
    </>}
    {busy === "select" && <p role="status">{t("orchestration.loginSaving")}</p>}
    {status && <p data-testid="fleet-login-result" role={status === "changed" ? "status" : "alert"}>
      {t(status === "changed" ? "orchestration.loginChanged"
        : status === "unknown" ? "orchestration.loginUnknown" : "orchestration.loginFailed")}
    </p>}
  </fieldset>;
}
