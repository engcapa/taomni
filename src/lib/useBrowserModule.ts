import { usePluginFrontendRegistry } from "./usePluginFrontendRegistry";
import { openPluginTab } from "./pluginTabs";
import { requestBrowserWorkbench } from "./browserWorkbenchActivation";

export const browserModule = { slug: "tao-browser", kind: "tao-browser" } as const;

/** Read the live, enabled registration. Never start a host just to draw an entry. */
export function useBrowserModule() {
  const registry = usePluginFrontendRegistry(browserModule.slug);
  const record = registry.records[browserModule.slug];
  return registry.status === "ready" && record?.lifecycle === "enabled" && !record.reason
    && record.manifest?.id === "taomni-plugin-tao-browser" && !!record.manifest.entry.frontend
    && record.manifest.tabs.some((tab) => tab.kind === browserModule.kind);
}

export function openBrowserModule() {
  const tabId = openPluginTab(browserModule);
  requestBrowserWorkbench(tabId);
  return tabId;
}
