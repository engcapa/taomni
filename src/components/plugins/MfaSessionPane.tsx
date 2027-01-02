import { useStorageModule } from "../../lib/useStorageModule";
import { lazy, Suspense, type ReactNode } from "react";
import { useT } from "../../lib/i18n";
import type { MfaRendererInput } from "../../lib/mfa/rendererContract";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { usePluginFrontendRegistry } from "../../lib/usePluginFrontendRegistry";
import { FLOATING_MFA_WIDTH } from "../../stores/app/layoutSlice";
import { useVaultStore } from "../../stores/vaultStore";
import { useAppStore } from "../../stores/appStore";
import { PluginTabPane } from "./PluginTabPane";

const BundledMfa = __TAOMNI_BUNDLED_MFA_RENDERER__
  ? lazy(() => import("../../../src-tauri/plugins/mfa/renderer/MfaView"))
  : null;
const SLUG = "mfa";

export function MfaSessionPane({ tabId, active, unavailableActions, ...input }: MfaRendererInput & {
  tabId: string;
  active: boolean;
  unavailableActions?: ReactNode;
}) {
  const t = useT();
  const activity = useStorageModule("totp", active);
  const { records, pending, status } = usePluginFrontendRegistry(SLUG);
  const record = records[SLUG];
  const unlocked = useVaultStore((state) => state.state === "unlocked");
  // Hidden tabs stay mounted. A portal from a background gate would capture
  // the whole window as soon as the user locks the Vault in Settings.
  if (!active && input.view === "manager" && !unlocked) return null;
  if (BundledMfa && status === "ready" && !pending.has(SLUG)
    && (!record || (record.lifecycle === "enabled" && !record.manifest?.entry.frontend))) {
    return <div className="contents" {...activity}><Suspense fallback={<p role="status">{t("plugins.loading")}</p>}><BundledMfa {...input} /></Suspense></div>;
  }

  return <div className="contents" {...activity}><PluginTabPane<MfaRendererInput> tab={{ id: tabId, plugin: { slug: SLUG, kind: input.view } }}
    active={active} componentProps={input} unavailableActions={unavailableActions}
    onOpenSettings={() => openSettingsSection("module-store")} /></div>;
}

export function MfaFloatingPane({ onExpand }: { onExpand: () => void }) {
  const t = useT();
  const floating = useAppStore((state) => state.floatingMfa);
  const close = useAppStore((state) => state.closeFloatingMfa);
  if (!floating.open) return null;

  return <div data-testid="mfa-floating-entry" className="fixed rounded-lg bg-[var(--taomni-panel-bg)]"
    aria-label={t("platform.mfaTitle")} style={{ ...floating.position, width: FLOATING_MFA_WIDTH, zIndex: floating.pinned ? "calc(var(--taomni-z-popover, 900) + 60)" : "calc(var(--taomni-z-popover, 900) + 50)" }}>
    <MfaSessionPane tabId="mfa-floating" active view="floating" onExpand={onExpand} unavailableActions={
      <button type="button" className="taomni-btn px-3 py-1" onClick={close}>{t("platform.mfaClose")}</button>
    } />
  </div>;
}
