import { PageZoomPanel } from "../ui/PageZoomPanel";
import { ExternalLink } from "lucide-react";
import "./pluginTabPanels.css";
import type { Tab } from "../../types";
import { useEffect } from "react";
import { usePluginFrontendRegistry } from "../../lib/usePluginFrontendRegistry";
import { OnFirstVisit } from "./OnFirstVisit";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { PluginTabPane } from "./PluginTabPane";
import { attachPluginTabPersistence } from "../../lib/pluginTabPersistence";
import { detachPluginTab } from "../../lib/pluginTabWindow";
import { useT } from "../../lib/i18n";
import { useAppStore } from "../../stores/appStore";
import { isLegacyPluginTab, LegacyPluginTabPane } from "./LegacyPluginTabPane";
import type { MailTabInfo } from "../../types";
import type { VncSessionProperties } from "../../lib/vnc/viewerContract";

export function PluginTabPanels({ tabs, activeTabId, onOpenSettings, onClose, onStatusMessage,
  onPersistVncProperties, onRememberVncCredentials, onDetachVnc, onDetachRdp, unifiedMailAccounts,
  onOpenMailAccount, onEditMailSession }: {
  tabs: Tab[];
  activeTabId: string | null;
  onOpenSettings: () => void;
  onClose: (tabId: string) => void;
  onStatusMessage: (message: string) => void;
  onPersistVncProperties: (tabId: string, sessionId: string, properties: VncSessionProperties) => Promise<void>;
  onRememberVncCredentials: (tabId: string, sessionId: string, password: string) => Promise<void>;
  onDetachVnc: (tabId: string, info: NonNullable<Tab["vnc"]>, title: string) => void;
  onDetachRdp: (tabId: string, info: NonNullable<Tab["rdp"]>, title: string) => void;
  unifiedMailAccounts: MailTabInfo[];
  onOpenMailAccount: (sessionId: string) => void;
  onEditMailSession: (sessionId: string) => void;
}) {
  const t = useT();
  useEffect(() => attachPluginTabPersistence(), []);
  return tabs.filter((tab) => tab.type === "plugin" || isLegacyPluginTab(tab)).map((tab) => (
    <PageZoomPanel active={tab.id === activeTabId && !["rdp", "vnc", "mail"].includes(tab.type)}
      key={tab.id}
      data-testid={tab.type === "servers" ? "servers-tab-panel" : undefined}
      className="absolute inset-0"
      style={{ display: tab.id === activeTabId ? "block" : "none" }}
    >
      <OnFirstVisit active={tab.id === activeTabId}>{tab.type !== "plugin" ? <LegacyPluginTabPane
        tab={tab}
        active={tab.id === activeTabId}
        onOpenSettings={onOpenSettings}
        onClose={onClose}
        onStatusMessage={onStatusMessage}
        onPersistVncProperties={onPersistVncProperties}
        onRememberVncCredentials={onRememberVncCredentials}
        onDetachVnc={onDetachVnc}
        onDetachRdp={onDetachRdp}
        unifiedMailAccounts={unifiedMailAccounts}
        onOpenMailAccount={onOpenMailAccount}
        onEditMailSession={onEditMailSession}
      /> : <GenericPluginPanel slug={tab.plugin?.slug ?? ""}>
        <div className="plugin-window-actions flex shrink-0 justify-end border-b border-[var(--taomni-divider)] p-1">
          <button type="button" data-testid="plugin-tab-detach" data-taomni-tooltip={t("plugins.detach")}
            className="taomni-btn px-2 py-1 text-ui-body" onClick={() => {
            void detachPluginTab(tab).catch((error) => useAppStore.getState().setStatusMessage(String(error)));
          }}><ExternalLink size={14} aria-hidden="true" /><span>{t("plugins.detach")}</span></button>
        </div>
        <div className="min-h-0 flex-1"><PluginTabPane tab={tab} active={tab.id === activeTabId} onOpenSettings={() => {
          openSettingsSection("module-store");
          onOpenSettings();
        }} /></div>
      </GenericPluginPanel>}</OnFirstVisit>
    </PageZoomPanel>
  ));
}


function GenericPluginPanel({ slug, children }: { slug: string; children: React.ReactNode }) {
  usePluginFrontendRegistry(slug);
  return <div className="plugin-window-frame flex h-full min-h-0 flex-col">{children}</div>;
}
