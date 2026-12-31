import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type LinkPreference = "ask" | "system" | "plugin";
export type LinkChoice = LinkPreference;
export type LinkAction = "plugin" | "system" | "copy" | "manage" | "cancel";

export interface WebLinkPreference {
  browserReady?: boolean;
  target: LinkPreference;
  revision: string;
  warning: boolean;
}

export interface LinkProposal {
  href: string;
  source: string;
  requestId: string;
  moduleId?: string;
  target: "default" | "system" | "plugin";
}

export interface LinkOffer {
  browserReady?: boolean;
  token: string;
  href: string;
  target: LinkPreference;
  warning: boolean;
}

export interface LinkWrite {
  accepted: boolean;
  preference: WebLinkPreference;
}

function target(value: unknown): value is LinkPreference {
  return value === "ask" || value === "plugin" || value === "system";
}

function checkedPreference(value: WebLinkPreference): WebLinkPreference {
  if (!value || !target(value.target) || typeof value.warning !== "boolean" ||
      typeof value.revision !== "string" || !value.revision || value.revision.length > 200) {
    throw new Error("LINK_STORAGE");
  }
  return { target: value.target, revision: value.revision, warning: value.warning,
    ...(value.browserReady === true ? { browserReady: true } : {}) };
}

export async function readWebLinkPreference(): Promise<WebLinkPreference> {
  return checkedPreference(await invoke("core_web_link", { request: { op: "read" } }));
}

export async function saveWebLinkPreference(expected: string, choice: LinkChoice): Promise<LinkWrite> {
  const request = choice === "plugin" ? { op: "saveBrowser", expected } : { op: "save", expected, target: choice };
  const result = await invoke<LinkWrite>("core_web_link", { request });
  if (typeof result?.accepted !== "boolean") throw new Error("LINK_STORAGE");
  const preference = checkedPreference(result.preference);
  if (result.accepted && (preference.target !== choice || preference.revision === expected)) {
    throw new Error("LINK_STORAGE");
  }
  return { accepted: result.accepted, preference };
}

export function listenWebLinkPreference(refresh: () => void) {
  return listen("core://web-link-policy", refresh);
}

export async function prepareWebLink(input: LinkProposal): Promise<LinkOffer> {
  const request = {
    op: "prepare",
    href: input.href,
    source: input.source,
    requestId: input.requestId,
    target: input.target,
    ...(input.moduleId === undefined ? {} : { moduleId: input.moduleId }),
  };
  const result = await invoke<LinkOffer>("core_web_link", { request });
  if (!result || result.href !== input.href || typeof result.token !== "string" ||
      !/^[0-9a-f]{32}$/.test(result.token) || !target(result.target) ||
      typeof result.warning !== "boolean" || (input.target !== "default" && result.target !== input.target)) {
    throw new Error("LINK_DENIED");
  }
  return result;
}

export async function decideWebLink(token: string, action: LinkAction): Promise<{ main: boolean }> {
  const request = action === "plugin" ? { op: "openBrowser", token } : { op: "decide", token, action };
  const result = await invoke<{ main: boolean } | null>("core_web_link", { request });
  if (action === "cancel") return { main: false };
  if (typeof result?.main !== "boolean") throw new Error("LINK_DENIED");
  return result;
}
