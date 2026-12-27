import { useCallback, useEffect, useRef, useState } from "react";
import { Plus, ShieldAlert } from "lucide-react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest, type P3SshEnvironment } from "../../lib/orchestration/ipc";
import { Button } from "../ui/Button";
import { useOrchestrationStore } from "../../stores/orchestrationStore";

interface FleetP3SshPanelProps {
  connected: boolean;
}

const INPUT_CLASS =
  "w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1 text-xs text-[var(--taomni-text)] focus:outline-none";

export function FleetP3SshPanel({ connected }: FleetP3SshPanelProps) {
  const t = useT();
  const generation = useOrchestrationStore((state) => state.generation);
  const current = useCallback(() => {
    const state = useOrchestrationStore.getState();
    return state.generation === generation && state.connected;
  }, [generation]);
  const [envs, setEnvs] = useState<P3SshEnvironment[]>([]);
  const [envId, setEnvId] = useState("");
  const [host, setHost] = useState("");
  const [port, setPort] = useState("22");
  const [account, setAccount] = useState("");
  const [fingerprint, setFingerprint] = useState("");
  const [worktreeRoot, setWorktreeRoot] = useState("");
  const [vaultRef, setVaultRef] = useState("");
  const [executorPath, setExecutorPath] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadRevision = useRef(0);
  const load = useCallback(async () => {
    const revision = ++loadRevision.current;
    const isLatest = () => current() && revision === loadRevision.current;
    if (!connected) { setEnvs([]); return; }
    try {
      const res = await orchestrationRequest<{ environments?: P3SshEnvironment[] }>("ssh.env_list");
      if (!isLatest()) return;
      if (!res.ok || !Array.isArray(res.result?.environments)) {
        setEnvs([]);
        setError(res.error?.messageKey ?? t("orchestration.readFailure"));
        return;
      }
      setEnvs(res.result.environments);
      setError(null);
    } catch {
      if (isLatest()) { setEnvs([]); setError(t("orchestration.readFailure")); }
    }
  }, [connected, current, t]);

  useEffect(() => {
    setEnvs([]);
    void load();
    return () => { loadRevision.current += 1; };
  }, [load]);

  const parsedPort = Number(port);
  const canSubmit =
    connected &&
    !saving &&
    !!envId.trim() &&
    !!host.trim() &&
    Number.isInteger(parsedPort) &&
    parsedPort >= 1 &&
    parsedPort <= 65535 &&
    !!account.trim() &&
    !!fingerprint.trim() &&
    !!worktreeRoot.trim();

  const handleRegister = async () => {
    if (!canSubmit) return;
    setSaving(true);
    setError(null);
    try {
      const payload: Record<string, unknown> = {
        envId: envId.trim(),
        host: host.trim(),
        port: parsedPort,
        restrictedAccount: account.trim(),
        hostFingerprint: fingerprint.trim(),
        worktreeRoot: worktreeRoot.trim(),
      };
      if (vaultRef.trim()) {
        payload.credentialVaultRef = vaultRef.trim();
      }
      if (executorPath.trim()) {
        payload.remoteExecutorPath = executorPath.trim();
      }
      const res = await orchestrationRequest("ssh.env_register", payload);
      if (!current()) return;
      if (!res.ok) {
        setError(res.error?.messageKey ?? "orch.error.invalidSshEnvironment");
        return;
      }
      setEnvId("");
      setHost("");
      setAccount("");
      setFingerprint("");
      setWorktreeRoot("");
      setVaultRef("");
      setExecutorPath("");
      await load();
    } catch {
      if (current()) setError(t("orchestration.readFailure"));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div
      data-testid="fleet-p3-ssh-panel"
      className="rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-2.5 space-y-2 text-xs"
    >
      <div className="flex justify-end">
        <Button data-testid="fleet-p3-ssh-refresh" disabled={!connected || saving}
          onClick={() => void load()}>{t("orchestration.refresh")}</Button>
      </div>
      <div className="grid grid-cols-3 gap-1.5">
        <input
          aria-label={t("orchestration.p3SshEnvId")}
          data-testid="fleet-p3-ssh-env-id"
          value={envId}
          onChange={(e) => setEnvId(e.target.value)}
          placeholder={t("orchestration.p3SshEnvId")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3SshHost")}
          data-testid="fleet-p3-ssh-host"
          value={host}
          onChange={(e) => setHost(e.target.value)}
          placeholder={t("orchestration.p3SshHost")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3SshPort")}
          data-testid="fleet-p3-ssh-port"
          value={port}
          onChange={(e) => setPort(e.target.value)}
          placeholder={t("orchestration.p3SshPort")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3SshAccount")}
          data-testid="fleet-p3-ssh-account"
          value={account}
          onChange={(e) => setAccount(e.target.value)}
          placeholder={t("orchestration.p3SshAccount")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3SshFingerprint")}
          data-testid="fleet-p3-ssh-fingerprint"
          value={fingerprint}
          onChange={(e) => setFingerprint(e.target.value)}
          placeholder={t("orchestration.p3SshFingerprint")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3SshRoot")}
          data-testid="fleet-p3-ssh-root"
          value={worktreeRoot}
          onChange={(e) => setWorktreeRoot(e.target.value)}
          placeholder={t("orchestration.p3SshRoot")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3SshVaultRef")}
          data-testid="fleet-p3-ssh-vault-ref"
          value={vaultRef}
          onChange={(e) => setVaultRef(e.target.value)}
          placeholder={t("orchestration.p3SshVaultRef")}
          className={INPUT_CLASS}
        />
        <input
          aria-label={t("orchestration.p3SshExecutorPath")}
          data-testid="fleet-p3-ssh-executor-path"
          value={executorPath}
          onChange={(e) => setExecutorPath(e.target.value)}
          placeholder={t("orchestration.p3SshExecutorPath")}
          className={INPUT_CLASS}
        />
      </div>
      <div className="flex items-center justify-between gap-2">
        {error ? (
          <span role="alert" className="text-[var(--taomni-danger)]">{error}</span>
        ) : (
          <span className="text-[var(--taomni-text-muted)]">
            {envs.length === 0 ? t("orchestration.p3SshEmpty") : `${envs.length}`}
          </span>
        )}
        <Button
          variant="primary"
          data-testid="fleet-p3-ssh-register"
          busy={saving}
          disabled={!canSubmit}
          onClick={() => void handleRegister()}
        >
          <Plus className="size-3.5" />
          {t("orchestration.p3SshRegister")}
        </Button>
      </div>
      {envs.length > 0 && (
        <ul data-testid="fleet-p3-ssh-list" className="space-y-1">
          {envs.map((env) => (
            <li
              key={env.envId}
              data-testid={`fleet-p3-ssh-item-${env.envId}`}
              className="flex items-center justify-between gap-2 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] px-2 py-1"
            >
              <span className="truncate font-mono text-[var(--taomni-text)]">
                {env.envId} · {env.restrictedAccount}@{env.host}:{env.port} ({env.worktreeRoot})
              </span>
              {env.frozen && (
                <span className="inline-flex items-center gap-1 text-[var(--taomni-danger)]">
                  <ShieldAlert className="size-3" />
                  {t("orchestration.p3SshFrozen")}
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
