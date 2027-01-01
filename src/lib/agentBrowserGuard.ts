/** Mirrors agent/browser_off.rs for stale renderer events. Core remains the
 * authority. These names are never registered as browser tools. */
export const AGENT_BROWSER_UNAVAILABLE =
  "agent-browser-unavailable: Taomni Agent browser control is unavailable.";

const localServers = ["taomni", "taomni_control", "taomni_sql", "taomni_redis"];
const browserServers = ["browser", "tao-browser", "tao_browser", "taomni_browser"];
const reserved = /^(?:browser|tao-browser|tao_browser|taomni_browser|desktop_browser|remote_browser|agent_browser|agent\.browser)(?:$|[_.:/-])/;

export function isAgentBrowserTool(name: unknown): boolean {
  if (typeof name !== "string") return false;
  const value = name.trim().toLowerCase().replace(/^mcp__/, "");
  const at = value.indexOf("__");
  if (at < 0) return reserved.test(value);
  const server = value.slice(0, at);
  if (browserServers.includes(server)) return true;
  return localServers.includes(server) && reserved.test(value.slice(at + 2).trim());
}

// The listener belongs to this WebView. Never hand arguments, page text,
// requested URLs or a permission ID to the notification surface.
const listeners = new Set<() => void>();

export function onAgentBrowserUnavailable(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function notifyAgentBrowserUnavailable() {
  for (const listener of listeners) listener();
}

/** A late renderer dispatch must return a negative tool result with the
 * original call ID, without resolving a session or executing an action. */
export function rejectAgentBrowserDispatch(name: unknown) {
  if (!isAgentBrowserTool(name)) return;
  notifyAgentBrowserUnavailable();
  throw new Error(AGENT_BROWSER_UNAVAILABLE);
}

export function reportAgentBrowserFailure(error: unknown): boolean {
  const reason = error instanceof Error ? error.message : error;
  if (reason !== AGENT_BROWSER_UNAVAILABLE) return false;
  notifyAgentBrowserUnavailable();
  return true;
}
