import { useEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useLocale, useT } from "../../lib/i18n";
import type { DatabaseBinding, DatabaseRecord } from "../../lib/orchestration/databaseSession";
import { authorizeAuthentication, reviewAuthentication } from "../../lib/orchestration/sshAuthentication";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

interface Props {
  binding: DatabaseBinding;
  record: DatabaseRecord;
  agent: string;
  owner: string;
  current: () => boolean;
  refresh: (lost: boolean) => void;
  withdraw: () => void;
}

export function FleetSshAuthentication({ binding, record, agent, owner, current, refresh, withdraw }: Props) {
  const t = useT();
  const { locale } = useLocale();
  const [stage, setStage] = useState<"opening" | "reviewing" | "submitting">();
  const [problem, setProblem] = useState<"expired" | "invalid">();
  const opener = useRef<HTMLButtonElement>(null);
  const pending = useRef<AbortController | null>(null);
  const mounted = useRef(false);
  const isLive = (controller: AbortController) => {
    const vault = useVaultStore.getState();
    return mounted.current && !controller.signal.aborted && pending.current === controller
      && document.visibilityState === "visible" && owner === useOrchestrationStore.getState().subscriptionId
      && vault.state === "unlocked" && !vault.transitionPending && !vault.requiresUnlock && current();
  };

  useEffect(() => {
    mounted.current = true;
    const hide = () => {
      if (document.visibilityState !== "visible") pending.current?.abort();
    };
    document.addEventListener("visibilitychange", hide);
    return () => {
      mounted.current = false;
      document.removeEventListener("visibilitychange", hide);
      pending.current?.abort();
    };
  }, []);

  async function inspect() {
    if (pending.current || !current() || document.visibilityState !== "visible") return;
    const controller = new AbortController();
    pending.current = controller;
    setProblem(undefined);
    setStage("opening");
    let timer: ReturnType<typeof setTimeout> | undefined;
    let sent = false;
    try {
      const review = await reviewAuthentication(binding, owner, record, agent);
      if (!isLive(controller)) return;
      const { target, route, expiresAtMs } = review;
      const host = target.host.includes(":") ? "[" + target.host + "]" : target.host;
      const via = route.mode === "custom" ? route.url
        : t(route.mode === "settings" ? "orchestration.usageProxySettings" : "orchestration.usageProxyDirect");
      timer = setTimeout(() => {
        if (!mounted.current || pending.current !== controller) return;
        controller.abort();
        setProblem("expired");
      }, Math.max(0, expiresAtMs - Date.now()));
      setStage("reviewing");
      const allow = await confirmAppDialog({
        signal: controller.signal, title: t("orchestration.sshAuthTitle"), danger: true,
        message: t("orchestration.sshAuthBody", {
          account: target.principal + "@" + host + ":" + target.port,
          environment: t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev"),
          fingerprint: target.ssh.hostKeySha256, route: via, version: review.moduleVersion,
          agent, task: binding.taskId, dispatch: record.dispatchId, operation: record.operationId,
          root: target.ssh.root, oid: target.ssh.expectedRevision, round: review.roundId,
          time: new Date(expiresAtMs).toLocaleTimeString(locale),
        }),
        confirmLabel: t("orchestration.sshAuthConfirm"),
      });
      clearTimeout(timer);
      if (!isLive(controller)) return;
      if (!allow) {
        withdraw();
        return;
      }
      if (Date.now() >= expiresAtMs) {
        setProblem("expired");
        return;
      }
      setStage("submitting");
      sent = true;
      await authorizeAuthentication(binding, owner, review);
      if (mounted.current && current()) refresh(!isLive(controller));
    } catch {
      if (sent && mounted.current && current()) refresh(true);
      else if (isLive(controller)) setProblem("invalid");
    } finally {
      clearTimeout(timer);
      if (pending.current === controller) pending.current = null;
      if (mounted.current) {
        setStage(undefined);
        if (document.activeElement === document.body && !sent) {
          requestAnimationFrame(() => opener.current?.focus({ preventScroll: true }));
        }
      }
    }
  }

  return <section className="space-y-2" data-testid="fleet-ssh-authentication">
    <p>{t("orchestration.sshAuthPrivate")}</p>
    {problem && <p role="alert" data-testid="fleet-ssh-auth-error">
      {t(problem === "expired" ? "orchestration.sshAuthExpired" : "orchestration.sshAuthInvalid")}
    </p>}
    <Button ref={opener} variant="primary" disabled={!!stage || !!problem} busy={!!stage}
      data-testid="fleet-ssh-auth-review" onClick={() => void inspect()}>
      {t("orchestration.sshAuthAction")}
    </Button>
  </section>;
}
