import { WebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useAppStore } from "../stores/appStore";
import { isTauriRuntime } from "./runtime";

const plugin = { slug: "calculator", kind: "calculator" };
const tabId = "plugin-calculator-main";

export async function openCalculatorTab(title: string): Promise<void> {
  const app = useAppStore.getState();
  const existing = app.tabs.find((tab) => tab.type === "plugin" && tab.plugin?.slug === plugin.slug && tab.plugin.kind === plugin.kind);
  if (existing) {
    app.setActiveSideTab("sessions");
    app.setActiveTab(existing.id);
    return;
  }
  if (isTauriRuntime()) {
    const detached = await WebviewWindow.getByLabel("plugin-" + tabId);
    if (detached) {
      await detached.setFocus();
      return;
    }
  }
  const current = useAppStore.getState();
  current.setActiveSideTab("sessions");
  if (current.tabs.some((tab) => tab.id === tabId)) current.setActiveTab(tabId);
  else current.addTab({ id: tabId, type: "plugin", title, closable: true, plugin });
}
