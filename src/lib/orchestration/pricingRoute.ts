import { fields } from "./workerOperation";

export type PricingMode = "settings" | "custom" | "direct";
export interface PricingRoute {
  proxyMode?: PricingMode;
  directMode?: boolean;
  proxyUrl?: string;
  endpointUrl?: string;
}

function address(raw: string, proxy: boolean) {
  if (raw.length > 2048 || new TextEncoder().encode(raw).length > 2048 || /[\s\p{Cc}\\?#]/u.test(raw) || !/^[a-z0-9]+:\/\/[^/@]+(?:\/|$)/i.test(raw)) return false;
  try {
    const url = new URL(raw);
    if (!url.hostname || url.username || url.password || url.port === "0") return false;
    if (proxy) return /^(https?|socks4a?|socks5h?):$/.test(url.protocol)
      && /^[a-z0-9]+:\/\/[^/]+\/?$/i.test(raw);
    return url.protocol === "https:" || (url.protocol === "http:"
      && (url.hostname === "[::1]" || /^127(?:\.\d{1,3}){3}$/.test(url.hostname)));
  } catch {
    return false;
  }
}

// An omitted route retries the active Core configuration. Editing a route
// in Settings explicitly includes the endpoint. Other callers can change
// only the proxy and leave the previously accepted endpoint untouched.
export function pricingParams(route?: PricingRoute): Record<string, unknown> | null {
  if (route === undefined) return {};
  if (!route || typeof route !== "object" || Array.isArray(route)
    || (route.endpointUrl !== undefined && typeof route.endpointUrl !== "string")
    || (route.directMode !== undefined && typeof route.directMode !== "boolean")
    || (route.proxyMode !== undefined && typeof route.proxyMode !== "string")
    || (route.proxyUrl !== undefined && typeof route.proxyUrl !== "string")) return null;
  const mode = route.proxyMode ?? (route.directMode ? "direct" : "settings");
  if (route.directMode !== undefined && route.directMode !== (mode === "direct")) return null;
  const endpoint = route.endpointUrl?.trim();
  const proxy = route.proxyUrl?.trim() ?? "";
  if (!["settings", "custom", "direct"].includes(mode) || (endpoint && !address(endpoint, false))
    || (mode === "custom" ? !address(proxy, true) : !!proxy)) return null;
  return { proxyMode: mode, directMode: mode === "direct",
    ...(endpoint === undefined ? {} : { endpointUrl: endpoint || null }),
    ...(mode === "custom" ? { proxyUrl: proxy } : {}) };
}

export function pricingResult(value: Record<string, unknown> | undefined, params: Record<string, unknown>) {
  if (!value || !fields(value, 6)) return false;
  const { proxyMode, directMode, remoteFetched, preservedTrustedTable, pricingVersion, modelCount } = value;
  return typeof proxyMode === "string" && ["direct", "custom", "settings"].includes(proxyMode)
    && directMode === (proxyMode === "direct")
    && typeof modelCount === "number" && Number.isInteger(modelCount) && modelCount > 0 && modelCount <= 4096
    && typeof pricingVersion === "string" && !!pricingVersion && !/[\s\p{Cc}]/u.test(pricingVersion)
    && new TextEncoder().encode(pricingVersion).length <= 128
    && typeof remoteFetched === "boolean" && typeof preservedTrustedTable === "boolean"
    && !(remoteFetched && preservedTrustedTable)
    && (!params.proxyMode || proxyMode === params.proxyMode)
    && (!Object.hasOwn(params, "endpointUrl") || remoteFetched === !!params.endpointUrl);
}
