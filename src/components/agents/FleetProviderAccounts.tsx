import { deepSeekCapability } from "../../lib/orchestration/deepSeekReview";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import {
  matches, nextWindowApplied, recheckApplied, rotationApplied, sameIdentity, seriesApplied,
  type Catalog, type Identity, type NextWindow, type Provider,
} from "../../lib/orchestration/providerAccounts";
import { FleetAccountEvidence } from "./FleetAccountEvidence";
import { FleetProviderSeries } from "./FleetProviderSeries";
import { FleetProviderLimit } from "./FleetProviderLimit";
import { useDeadline } from "./FleetApproval";
import { usd } from "./budgetPeriod";
import { Button } from "../ui/Button";

export function FleetProviderAccounts({ disabled }: { disabled: boolean }) {
  const { generation, connected, capabilities, windowLabel, subscriptionId } = useOrchestrationStore();
  const epoch = useVaultStore((state) => state.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.requiresUnlock || s.transitionPending);
  const unlocked = useVaultStore((s) => s.state === "unlocked");
  const deepSeek = unlocked && !!subscriptionId
    && capabilities.includes("model.review") && capabilities.includes(deepSeekCapability);
  if (locked || !connected || windowLabel !== "main" || !generation || !capabilities.includes("provider.accounts")) return null;
  return <AccountSettings key={JSON.stringify([generation, epoch, subscriptionId, unlocked, deepSeek, capabilities.includes("model.gemini"),
    capabilities.includes("provider.nextWindow"), capabilities.includes("provider.windowSeries")])}
    generation={generation} disabled={disabled} deepSeek={deepSeek} />;
}

function AccountSettings({ generation, disabled, deepSeek }: { generation: string; disabled: boolean; deepSeek: boolean }) {
  const t = useT();
  const gemini = useOrchestrationStore((s) => s.capabilities.includes("model.gemini"));
  const evidence = useOrchestrationStore((s) => s.capabilities.includes("provider.accountEvidence"));
  const upcoming = useOrchestrationStore((s) => s.capabilities.includes("provider.nextWindow"));
  const series = useOrchestrationStore((s) => s.capabilities.includes("provider.windowSeries"));
  const subscription = useOrchestrationStore((s) => s.subscriptionId);
  const [future, setFuture] = useState("");
  const [provider, setProvider] = useState<Provider>("claude-code");
  const [report, setReport] = useState<Catalog>();
  const [selected, setSelected] = useState("");
  const [busy, setBusy] = useState<"list" | "select" | "limit">();
  const [status, setStatus] = useState<"changed" | "unknown" | "failed" | "planned" | "cancelled" | "armed" | "withdrawn">();
  const pending = useRef(false);
  const decision = useRef<AbortController | null>(null);
  const active = useRef(false);
  const read = useRef<HTMLButtonElement>(null);
  const nextDecision = useRef<AbortController | null>(null);
  const sourceEpoch = useVaultStore((s) => s.securityEpoch);
  useEffect(() => {
    active.current = true;
    return () => { active.current = false; decision.current?.abort(); };
  }, []);
  useEffect(() => {
    if (status && document.activeElement === document.body) read.current?.focus({ preventScroll: true });
  }, [status]);

  const current = report?.items.find((item) => item.active);
  const chosen = report?.items.find((item) => item.slotRef === selected);
  const plan = report?.rotation;
  const candidate = plan ? report?.items.find((row) => row.slotRef === plan.slotRef) : chosen;
  const expired = useDeadline(chosen?.rotateAtMs);
  const due = useDeadline(plan?.atMs);
  const staged = report?.nextWindows?.find((row) => row.slotRef === future);
  const passed = useDeadline(report?.nextWindows?.[0].startsAtMs);
  useLayoutEffect(() => {
    const revoke = () => nextDecision.current?.abort();
    if (passed || disabled) revoke();
    const hide = () => { if (document.hidden) revoke(); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      document.removeEventListener("visibilitychange", hide);
      revoke();
    };
  }, [disabled, passed]);
  const checking = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    const cancel = () => { if (document.hidden || disabled) checking.current?.abort(); };
    cancel();
    document.addEventListener("visibilitychange", cancel);
    return () => {
      document.removeEventListener("visibilitychange", cancel);
      checking.current?.abort();
    };
  }, [disabled]);

  function accountLive(controller: AbortController) {
    const state = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    return active.current && !disabled && !document.hidden && !controller.signal.aborted
      && state.connected && state.generation === generation && state.windowLabel === "main"
      && state.capabilities.includes("provider.accounts")
      && (provider !== "deepseek" || (state.subscriptionId === subscription && !!subscription && deepSeek
        && state.capabilities.includes(deepSeekCapability) && state.capabilities.includes("model.review") && vault.state === "unlocked"))
      && (provider !== "google-gemini" || state.capabilities.includes("model.gemini"))
      && vault.securityEpoch === sourceEpoch && vault.state !== "locked" && !vault.requiresUnlock && !vault.transitionPending;
  }
  const describe = (item: Identity) => t("orchestration.loginIdentity", {
    alias: item.accountAlias, instance: item.instanceAlias, generation: item.credentialGeneration,
  }) + (item.modelBroker ? " · " + t("orchestration.modelAccount") + " · " + (item.ceiling
    ? t("orchestration.chargeCap", { per: usd(item.ceiling.requestNanoUsd), count: item.ceiling.requests,
      total: usd(item.ceiling.totalNanoUsd) })
    : t("orchestration.chargeUnbounded")) : "");
  const reset = () => {
    setReport(undefined);
    setSelected("");
    setFuture("");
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
    if (pending.current || disabled || !report || !chosen || chosen.active || plan) return;
    pending.current = true;
    const controller = new AbortController();
    decision.current = controller;
    try {
      const confirmed = await confirmAppDialog({
        signal: provider === "google-gemini" || provider === "deepseek" ? controller.signal : undefined,
        title: t("orchestration.loginChange"),
        message: t("orchestration.loginDecision", { provider, target: describe(chosen) }),
        confirmLabel: t("orchestration.loginChange"),
        danger: true,
      });
      if (!confirmed || controller.signal.aborted || !active.current
        || (provider === "deepseek" && !accountLive(controller))) return;
      setBusy("select");
      reset();
      const reply = await invoke<Catalog>("orchestration_provider_accounts", {
        request: { generation, provider, activate: { slotRef: chosen.slotRef, review: report.review, confirmed } },
      });
      if (!active.current || (provider === "deepseek" && !accountLive(controller))) return;
      if (matches(reply, generation, provider) && report.review !== reply.review && !reply.requiresSelection && !reply.rotation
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
      decision.current = null;
      if (active.current) setBusy(undefined);
    }
  }

  async function recheck(allow: boolean) {
    if (pending.current || disabled || !report || !current?.limit
      || current.limit.phase !== (allow ? "review" : "armed")) return;
    const controller = new AbortController();
    if (!accountLive(controller)) return;
    checking.current = controller;
    pending.current = true;
    const title = t(allow ? "orchestration.limitAllow" : "orchestration.limitCancel");
    try {
      const confirmed = await confirmAppDialog({
        title, danger: true, confirmLabel: title, signal: controller.signal,
        message: [
          t(allow ? "orchestration.limitAllowConfirm" : "orchestration.limitCancelConfirm", {
            alias: current.accountAlias, version: current.credentialGeneration, provider,
          }),
          allow && current.limit.cause === "resourceQuota" && t("orchestration.limitGoogleQuota"),
          current.limit.outage && t("orchestration.limitUnavailable", {
            status: String(current.limit.outage.status), time: new Date(current.limit.outage.seenAtMs).toLocaleString(),
          }),
          allow && current.limit.outage && t("orchestration.limitOutageReview"),
        ].filter(Boolean).join("\n"),
      });
      if (!confirmed || !accountLive(controller)) return;
      setBusy("limit");
      setStatus(undefined);
      const recheck = { review: report.review, slotRef: current.slotRef, allow, confirmed };
      const reply = await invoke<Catalog>("orchestration_provider_accounts", {
        request: { generation, provider, recheck },
      });
      if (!active.current) return;
      if (!accountLive(controller) || !recheckApplied(report, reply, current, allow)) throw new Error();
      setReport(reply);
      setStatus(allow ? "armed" : "withdrawn");
    } catch {
      if (active.current) { reset(); setStatus("unknown"); }
    } finally {
      pending.current = false;
      checking.current = null;
      if (active.current) setBusy(undefined);
    }
  }

  function windowText(row: NextWindow) {
    return t("orchestration.loginFutureDates", {
      version: row.credentialGeneration,
      start: new Date(row.startsAtMs).toISOString(), end: new Date(row.expiresAtMs).toISOString(),
    });
  }

  async function scheduleNext(rows?: NextWindow[], cancel = false) {
    if (!report || !upcoming || pending.current || disabled || document.hidden || (rows && !series)) return;
    const first = rows?.[0] ?? staged;
    if (!first || (cancel ? !rows || !plan?.series : !current || plan || passed)) return;
    const controller = new AbortController();
    nextDecision.current = controller;
    pending.current = true;
    const usable = () => {
      const state = useOrchestrationStore.getState();
      return accountLive(controller) && state.subscriptionId === subscription
        && state.capabilities.includes("provider.nextWindow")
        && (!rows || state.capabilities.includes("provider.windowSeries"));
    };
    const title = t(cancel ? "orchestration.loginSeriesCancel" : rows
      ? "orchestration.loginSeriesReview" : "orchestration.loginFutureBook");
    let submitted = false;
    try {
      const confirmed = await confirmAppDialog({
        signal: controller.signal, title, confirmLabel: title, danger: true,
        message: cancel ? t("orchestration.loginSeriesWithdraw", {
          provider, account: plan!.accountAlias, windows: rows!.map(windowText).join("\n"),
          at: new Date(plan!.series!.approvedAtMs).toISOString(),
        }) : rows ? t("orchestration.loginSeriesDecision", {
          provider, current: describe(current!), windows: rows.map(windowText).join("\n"),
        }) : t("orchestration.loginFutureDecision", {
          provider, current: describe(current!), window: windowText(first),
        }),
      });
      if (!confirmed || !usable() || (!cancel && first.startsAtMs <= Date.now())) return;
      const { slotRef, startsAtMs, expiresAtMs } = first;
      const action = cancel ? { kind: "cancelSeries", windows: rows, approvedAtMs: plan!.series!.approvedAtMs }
        : rows ? { kind: "scheduleSeries", windows: rows } : { kind: "scheduleNext", slotRef, startsAtMs, expiresAtMs };
      setBusy("select");
      reset();
      submitted = true;
      const reply = await invoke<Catalog>("orchestration_provider_accounts", {
        request: { generation, provider, rotate: { action, review: report.review, confirmed } },
      });
      if (!active.current) return;
      if (!usable() || (!cancel && Date.now() >= startsAtMs)
        || !(rows ? seriesApplied(report, reply, rows, cancel) : nextWindowApplied(report, reply, first))) {
        setStatus("unknown");
        return;
      }
      setReport(reply);
      setStatus(cancel ? "cancelled" : "planned");
    } catch {
      if (active.current) setStatus(submitted ? "unknown" : "failed");
    } finally {
      pending.current = false;
      nextDecision.current = null;
      if (active.current) setBusy(undefined);
    }
  }

  async function rotate(next?: Identity) {
    if (!report || plan?.series || pending.current || disabled || (next ? !next.rotateAtMs || expired || plan : !plan)) return;
    const at = next?.rotateAtMs ?? plan?.atMs;
    if (!at) return;
    const title = t(next ? "orchestration.loginSchedule" : "orchestration.loginUnschedule");
    pending.current = true;
    const controller = new AbortController();
    decision.current = controller;
    try {
      const time = new Date(at).toLocaleString();
      const confirmed = await confirmAppDialog({
        signal: provider === "google-gemini" || provider === "deepseek" ? controller.signal : undefined,
        title, confirmLabel: title, danger: true,
        message: next ? t("orchestration.loginScheduleDecision", { target: describe(next), provider, time })
          : t("orchestration.loginCancelDecision", { provider, time, alias: plan!.accountAlias, version: plan!.credentialGeneration }),
      });
      if (!confirmed || controller.signal.aborted || !active.current
        || (provider === "deepseek" && !accountLive(controller))) return;
      setBusy("select");
      reset();
      if (next && at <= Date.now()) { setStatus("failed"); return; }
      const action = next ? { kind: "schedule", slotRef: next.slotRef } : { kind: "cancel" };
      const reply = await invoke<Catalog>("orchestration_provider_accounts", {
        request: { generation, provider, rotate: { action, review: report.review, confirmed } },
      });
      if (!active.current || (provider === "deepseek" && !accountLive(controller))) return;
      if (!rotationApplied(report, reply, next)) { setStatus("unknown"); return; }
      setReport(reply);
      setStatus(next ? "planned" : "cancelled");
    } catch {
      if (active.current) setStatus("unknown");
    } finally {
      pending.current = false;
      decision.current = null;
      if (active.current) setBusy(undefined);
    }
  }

  return <fieldset className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3 text-xs"
    disabled={disabled || !!busy} data-testid="fleet-login">
    <legend className="font-medium">{t("orchestration.loginTitle")}</legend>
    <p>{t("orchestration.loginHelp")}</p>
    <label className="block">{t("orchestration.loginProvider")}
      <select className="taomni-input w-full" data-testid="fleet-login-provider" value={provider}
        onChange={(e) => {
          const value = e.target.value;
          if (pending.current || !(value === "claude-code" || value === "codex" || (value === "google-gemini" && gemini)
            || (value === "deepseek" && deepSeek))) return;
          reset();
          setProvider(value);
        }}>
        <option value="claude-code">Claude Code</option>
        <option value="codex">Codex</option>
        {deepSeek && <option value="deepseek">DeepSeek API</option>}
        {gemini && <option value="google-gemini">Gemini API</option>}
      </select>
    </label>
    {provider === "deepseek" && <p data-testid="fleet-deepseek-account">{t("orchestration.deepSeekAccount")}</p>}
    {provider === "google-gemini" && <p data-testid="fleet-gemini-account">{t("orchestration.geminiAccount")}</p>}
    <Button ref={read} data-testid="fleet-login-read" busy={busy === "list"} onClick={() => void refresh()}>
      {t("orchestration.loginRead")}
    </Button>
    {report && <>
      <p className="break-all" data-testid="fleet-login-active">{current
        ? t("orchestration.loginCurrent", { target: describe(current) })
        : t(report.requiresSelection ? "orchestration.loginStale" : "orchestration.loginNone")}</p>
      {current?.limit && <FleetProviderLimit limit={current.limit}
        busy={busy === "limit"} onDecision={(allow) => void recheck(allow)} />}
      {report.unavailable > 0 && <p role="status">{t("orchestration.loginInvalid", { count: report.unavailable })}</p>}
      {plan && <>
        <p className="break-all" data-testid="fleet-login-rotation">
          {t("orchestration.loginScheduled", { alias: plan.accountAlias, version: plan.credentialGeneration,
            time: new Date(plan.atMs).toLocaleString() })}
        </p>
        {plan.nextWindow && <p role="status" className="break-words" data-testid="fleet-login-upcoming">
          {windowText(plan.nextWindow)} {t("orchestration.loginFutureHint")}
        </p>}
        {!plan.available && !plan.nextWindow && <p role="alert">{t("orchestration.loginReplacementMissing")}</p>}
        {due && <p role="status">{t("orchestration.loginDue")}</p>}
        {!plan.series && <Button data-testid="fleet-login-unschedule" onClick={() => void rotate()}>
          {t("orchestration.loginUnschedule")}
        </Button>}
      </>}
      {!plan && report.items.some((item) => !item.active) && <>
        <label className="block">{t("orchestration.loginTarget")}
          <select data-testid="fleet-login-choice" className="taomni-input w-full" value={selected}
            onChange={(e) => { if (pending.current) return; setSelected(e.target.value); setFuture(""); setStatus(undefined); }}>
            <option value="">{t("orchestration.loginChoose")}</option>
            {report.items.filter((item) => !item.active).map((item) => (
              <option key={item.slotRef} value={item.slotRef}>{describe(item)}</option>
            ))}
          </select>
        </label>
        {chosen && <p className="break-all">{describe(chosen)}</p>}
        {chosen?.limit && <FleetProviderLimit limit={chosen.limit} busy={false} />}
        <Button data-testid="fleet-login-select" disabled={!chosen || chosen.active} onClick={() => void change()}>
          {t("orchestration.loginChange")}
        </Button>
        {chosen?.rotateAtMs && <div className="space-y-1">
          <p>{expired ? t("orchestration.loginDue") : t("orchestration.loginScheduleHint",
            { time: new Date(chosen.rotateAtMs).toLocaleString() })}</p>
          <Button data-testid="fleet-login-schedule" disabled={expired} onClick={() => void rotate(chosen)}>
            {t("orchestration.loginSchedule")}
          </Button>
        </div>}
      </>}
      {upcoming && current && !plan && report.nextWindows && <div className="space-y-1">
        <label className="block">{t("orchestration.loginFutureLabel")}
          <select className="taomni-input w-full" value={future} disabled={passed} data-testid="fleet-login-next-window"
            onChange={(e) => {
              if (pending.current) return;
              setFuture(e.target.value);
              setSelected("");
              setStatus(undefined);
            }}>
            <option value="">{t("orchestration.loginFutureChoose")}</option>
            {report.nextWindows.map((row) => (
              <option key={row.slotRef} value={row.slotRef}>{windowText(row)}</option>
            ))}
          </select>
        </label>
        <p role="status" className="break-words" data-testid="fleet-login-next-terms">
          {staged && windowText(staged)} {t(passed ? "orchestration.loginDue" : "orchestration.loginFutureHint")}
        </p>
        <Button data-testid="fleet-login-next-schedule" disabled={passed || !staged} onClick={() => void scheduleNext()}>
          {t("orchestration.loginFutureBook")}
        </Button>
      </div>}
      {series && upcoming && !selected && !future && <FleetProviderSeries
        key={report.review} report={report} expired={passed} describe={windowText}
        decide={(rows, cancel) => void scheduleNext(rows, cancel)} />}
      {evidence && !!subscription && !busy && !disabled && (current || candidate) && <FleetAccountEvidence
        key={JSON.stringify([report.review, candidate?.slotRef])} catalog={report} current={current} candidate={candidate} />}
    </>}
    {busy === "select" && <p role="status">{t("orchestration.loginSaving")}</p>}
    {status && <p data-testid="fleet-login-result" role={status === "failed" || status === "unknown" ? "alert" : "status"}>
      {t(status === "changed" ? "orchestration.loginChanged"
        : status === "armed" ? "orchestration.limitSaved"
        : status === "withdrawn" ? "orchestration.limitWithdrawn"
        : status === "planned" ? "orchestration.loginPlanned"
        : status === "cancelled" ? "orchestration.loginCancelled"
        : status === "unknown" ? "orchestration.loginUnknown" : "orchestration.loginFailed")}
    </p>}
  </fieldset>;
}
