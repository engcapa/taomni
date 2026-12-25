import { useEffect, useState } from "react";
import { Globe, MessageSquare, Terminal } from "lucide-react";
import { useT } from "../../lib/i18n";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { SettingsSwitch } from "../ui/SettingsSwitch";

/** Independent default-OFF P3 remote integration toggles (TASK-24a/b/c, UI-CHK-03). */
export function FleetP3ControlsSection() {
  const t = useT();
  const connected = useOrchestrationStore((s) => s.connected);
  const p3Switches = useOrchestrationStore((s) => s.p3Switches);
  const fetchP3Switches = useOrchestrationStore((s) => s.fetchP3Switches);
  const updateP3Switches = useOrchestrationStore((s) => s.updateP3Switches);
  const [savingKey, setSavingKey] = useState<string | null>(null);

  useEffect(() => {
    if (connected) {
      void fetchP3Switches();
    }
  }, [connected, fetchP3Switches]);

  const toggle = async (
    key: "sshEnvEnabled" | "imBotEnabled" | "externalMcpEnabled",
    nextVal: boolean,
  ) => {
    if (!connected) return;
    setSavingKey(key);
    try {
      const ok = await updateP3Switches({ [key]: nextVal });
      if (!ok) {
        throw new Error(useOrchestrationStore.getState().error ?? "orch.error.p3SettingsFailed");
      }
    } finally {
      setSavingKey(null);
    }
  };

  return (
    <section
      data-testid="fleet-p3-controls"
      className="border-t border-[var(--taomni-card-border)] pt-3 space-y-2.5"
    >
      <div>
        <div className="font-medium text-[var(--taomni-text)]">{t("orchestration.p3SectionTitle")}</div>
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.p3SectionHint")}</p>
      </div>
      <SettingsSwitch
        data-testid="fleet-p3-ssh-switch"
        label={t("orchestration.p3SshLabel")}
        description={t("orchestration.p3SshDesc")}
        icon={<Terminal className="size-4" />}
        checked={p3Switches.sshEnvEnabled}
        saving={!connected || savingKey === "sshEnvEnabled"}
        tone="warning"
        onToggle={() => toggle("sshEnvEnabled", !p3Switches.sshEnvEnabled)}
      />
      <SettingsSwitch
        data-testid="fleet-p3-im-switch"
        label={t("orchestration.p3ImLabel")}
        description={t("orchestration.p3ImDesc")}
        icon={<MessageSquare className="size-4" />}
        checked={p3Switches.imBotEnabled}
        saving={!connected || savingKey === "imBotEnabled"}
        tone="info"
        onToggle={() => toggle("imBotEnabled", !p3Switches.imBotEnabled)}
      />
      <SettingsSwitch
        data-testid="fleet-p3-mcp-switch"
        label={t("orchestration.p3McpLabel")}
        description={t("orchestration.p3McpDesc")}
        icon={<Globe className="size-4" />}
        checked={p3Switches.externalMcpEnabled}
        saving={!connected || savingKey === "externalMcpEnabled"}
        tone="warning"
        onToggle={() => toggle("externalMcpEnabled", !p3Switches.externalMcpEnabled)}
      />
    </section>
  );
}
