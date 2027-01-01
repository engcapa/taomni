// DEV preview only. The host, not this model, enforces native routing and storage.
type Item = {
  id: string; name: string; enabled: boolean;
  preferences: { network: Record<string, unknown>; search: string; showCompleted: boolean };
  bookmarks: { title: string; url: string }[];
};
function identity(name: string): Item {
  return {
    id: crypto.randomUUID(), name, enabled: true, bookmarks: [],
    preferences: { search: "https://www.bing.com/search?q={query}", network: { mode: "direct" }, showCompleted: true },
  };
}
function fresh() {
  const first = identity("Default");
  return {
    revision: 0, hostInstance: crypto.randomUUID(), engine: "blocked", reason: "G-CEF-01", version: "0.2.0",
    policyRevision: 0, sandboxPreference: "always", routeRevisions: {} as Record<string, number>,
    settings: {
      profile: { defaultId: first.id, identities: [first], startup: "ask",
        rules: [] as { id: string; selector: unknown; identityId: string }[] },
      custom: {} as Record<string, Record<string, unknown>>,
    },
  };
}
const initial = fresh();
export function browserControlPreview(command: string, payload: unknown, values: string[]) {
  const state: ReturnType<typeof fresh> = values[0] ? JSON.parse(values[0]) : structuredClone(initial);
  const profile = state.settings.profile;
  state.policyRevision ??= 0;
  state.sandboxPreference ??= "always";
  state.routeRevisions ??= {};
  function project() {
    const caps = ["nativeDirect", "proxy", "webRtc", "webTransport", "devices", "sandboxDiagnostic", "display", "observation"];
    return { ...state, networkStatus: {
      policyRevision: state.policyRevision, sandboxPreference: state.sandboxPreference, diagnosticAvailable: false,
      applicationRevision: "0", applicationRoute: "direct", repairRequired: false, transportPolicy: "unavailable",
      capabilities: Object.fromEntries(caps.map((key) => [key, { state: "unknown", reason: "G-CEF-01" }])),
      identities: Object.fromEntries(profile.identities.map((i) => [i.id, {
        effectiveRoute: "blocked", reviewRequired: true, routeRevision: state.routeRevisions[i.id] ?? 0,
        tabs: 0, downloads: 0, actualSandbox: "notRunning", reason: "G-CEF-01",
      }])),
    } };
  }
  if (command === "browser/state") return project();
  const data = payload as { ephemeral?: boolean; identityId: string; hostInstance: string; revision: number; input: string;
    review?: { policyRevision: number; routeRevision: number; applicationRevision: string };
    edit: { action: string; policyRevision: number; value: string; name: string; enabled: boolean; mode: string; url: string; title: string;
      host: string; port: number; kind: string; template: string; selector: unknown; ruleId: string } };
  const item = command === "browser/resolve" && data.ephemeral
    ? { ...identity("Private"), id: "private" }
    : profile.identities.find((i) => i.id === data.identityId);
  if (!item || data.hostInstance !== state.hostInstance || data.revision !== state.revision) throw Error("browser-stale");
  if (command === "browser/resolve") {
    const input = data.input.trim();
    const url = new URL(input.includes(":") ? input : input.includes(".") ? "https://" + input :
      item.preferences.search.replace("{query}", encodeURIComponent(input)));
    if (!item.enabled || !["http:", "https:"].includes(url.protocol) || url.password || url.username) throw Error("invalid-url");
    return { identityId: item.id, address: url.href, origin: url.origin, effective: "blocked" };
  }
  if (command !== "browser/edit") throw Error("denied");
  const edit = data.edit;
  if (data.review && (data.review.policyRevision !== state.policyRevision ||
      data.review.applicationRevision !== "0" || data.review.routeRevision !== (state.routeRevisions[item.id] ?? 0))) {
    throw Error("browser-stale");
  }
  if (["network", "saveProxy", "resetNetwork"].includes(edit.action)) {
    state.routeRevisions[item.id] = (state.routeRevisions[item.id] ?? 0) + 1;
  }
  switch (edit.action) {
    case "setSandboxPrompt":
      if (!["always", "askEachLaunch"].includes(edit.value) || edit.policyRevision !== state.policyRevision) {
        throw Error("browser-stale");
      }
      state.policyRevision++;
      state.sandboxPreference = edit.value;
      break;
    case "create": profile.identities.push(identity(edit.name)); break;
    case "rename": item.name = edit.name; break;
    case "setDefault": profile.defaultId = item.id; break;
    case "enable": item.enabled = edit.enabled; break;
    case "remove": profile.identities = profile.identities.filter((i) => i !== item); break;
    case "startup": profile.startup = edit.mode; break;
    case "search":
      if (!edit.template.startsWith("https://") || edit.template.split("{query}").length !== 2) throw Error("invalid-search");
      item.preferences.search = edit.template;
      break;
    case "showCompleted": item.preferences.showCompleted = edit.enabled; break;
    case "network":
      item.preferences.network = edit.mode === "custom" ? state.settings.custom[item.id] ?? { mode: "reconfigure" } :
        { mode: edit.mode === "app" ? "application" : "direct" };
      break;
    case "resetNetwork":
      delete state.settings.custom[item.id];
      item.preferences.network = { mode: "direct" };
      break;
    case "saveProxy":
      item.preferences.network = { mode: "manual", kind: edit.kind, host: edit.host, port: edit.port };
      state.settings.custom[item.id] = item.preferences.network;
      break;
    case "addRule": profile.rules.push({ id: crypto.randomUUID(), selector: edit.selector, identityId: item.id }); break;
    case "deleteRule": profile.rules = profile.rules.filter((r) => r.id !== edit.ruleId); break;
    case "clearBookmarks": item.bookmarks = []; break;
    case "bookmark": item.bookmarks.unshift({ title: edit.title, url: edit.url }); break;
    case "unbookmark": item.bookmarks = item.bookmarks.filter((b) => b.url !== edit.url); break;
    default: throw Error("denied");
  }
  if (edit.action !== "setSandboxPrompt") state.revision++;
  values[0] = JSON.stringify(state);
  return project();
}
