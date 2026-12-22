import type { SessionConfig } from "../../lib/ipc";
import type { Tab } from "../../types";

export interface CreatePlacement {
  requestId: string;
  sftpUploadPaths?: string[];
  placement: "main" | "detached" | "direct";
}

// Queue entries, Vault retries and password prompts keep the same private
// session copy. Cancellation drops the last reference, including the intent.
const requests = new WeakMap<SessionConfig, CreatePlacement>();
const launch = Symbol("create-session-launch");
type CreatedTab = Tab & { [launch]?: CreatePlacement & { sessionId: string; tabId: string } };

export function queuedCreation(saved: SessionConfig, placement: CreatePlacement): SessionConfig {
  const session = { ...saved };
  requests.set(session, placement);
  return session;
}

export function opensAsSftp(session: SessionConfig) {
  return session.session_type === "SFTP" || Boolean(requests.get(session)?.sftpUploadPaths);
}

export function afterJump(original: SessionConfig, authenticated: SessionConfig) {
  const request = requests.get(original);
  if (!request || original.id !== authenticated.id) return authenticated;
  requests.delete(original);
  return queuedCreation(authenticated, request);
}

// Symbol fields survive immutable tab updates while remaining absent from
// JSON, native IPC, credentials, session options and resume records.
export function createdTabFields(session: SessionConfig | undefined, tabId: string) {
  const request = session && requests.get(session);
  if (!request || !session) return {};
  requests.delete(session);
  return { [launch]: { ...request, sessionId: session.id, tabId } };
}

export function tabLaunch(tab: CreatedTab) {
  const intent = tab[launch];
  return intent && intent.tabId === tab.id && intent.sessionId === tab.sessionId
    ? intent : undefined;
}

export function tabPlacement(tab: CreatedTab) {
  return tabLaunch(tab)?.placement;
}
