import type { OrchestrationTask } from "./ipc";

/** Host-selected identity only. No executable or provider arguments cross the UI. */
export interface AcpPeer {
  name: string;
  version: string;
  peerRef: string;
  activeResume?: true;
  residentResume?: true;
  backgroundResume?: true;
  backgroundHistoryResume?: true;
  backgroundTreeResume?: true;
  backgroundTreeHistoryResume?: true;
  inlineWorkspace?: true;
  isolation?: "linux-bwrap-workspace-v1" | "linux-bwrap-text-v1" | "windows-lpac-text-v1" | "windows-lpac-workspace-v1" | "macos-wasi-text-v1" | "macos-wasi-workspace-v1";
}

export function readAcpPeer(value: unknown): AcpPeer | null {
  if (!value || typeof value !== "object") return null;
  const {
    name, version, peerRef, isolation, inlineWorkspace, activeResume, residentResume, backgroundResume,
    backgroundHistoryResume, backgroundTreeResume, backgroundTreeHistoryResume,
  } = value as Partial<AcpPeer>;
  const valid = (label: unknown): label is string => typeof label === "string"
    && /^[a-zA-Z0-9][a-zA-Z0-9_.+-]{0,95}$/.test(label);
  const inline = isolation === "linux-bwrap-workspace-v1";
  if (inline ? inlineWorkspace !== true : inlineWorkspace !== undefined) return null;
  const offline = inline || isolation === "linux-bwrap-text-v1" || isolation === "windows-lpac-text-v1" || isolation === "windows-lpac-workspace-v1"
    || isolation === "macos-wasi-text-v1" || isolation === "macos-wasi-workspace-v1";
  const expected = 3 + Number(inline) + Number(offline) + Number(!!activeResume) + Number(!!residentResume)
    + Number(!!backgroundResume) + Number(!!backgroundHistoryResume) + Number(!!backgroundTreeResume)
    + Number(!!backgroundTreeHistoryResume);
  if ((backgroundTreeHistoryResume !== undefined && (backgroundTreeHistoryResume !== true || backgroundTreeResume !== true))
    || (backgroundTreeResume !== undefined && (backgroundTreeResume !== true || backgroundResume !== true
    || backgroundHistoryResume !== undefined))
    || (backgroundHistoryResume !== undefined && (backgroundHistoryResume !== true || backgroundResume !== true))
    || (backgroundResume !== undefined && (backgroundResume !== true || activeResume !== true))
    || (residentResume !== undefined && (residentResume !== true || activeResume !== true))
    || (activeResume !== undefined && (activeResume !== true || offline)) || (!offline && isolation !== undefined)
    || Object.keys(value).length !== expected || !valid(name) || !valid(version)
    || typeof peerRef !== "string" || !/^[a-f0-9]{64}$/.test(peerRef)) return null;
  if (activeResume) return {
    name, version, peerRef, activeResume,
    ...(residentResume ? { residentResume } : {}), ...(backgroundResume ? { backgroundResume } : {}),
    ...(backgroundHistoryResume ? { backgroundHistoryResume } : {}),
    ...(backgroundTreeResume ? { backgroundTreeResume } : {}),
    ...(backgroundTreeHistoryResume ? { backgroundTreeHistoryResume } : {}),
  };
  if (inline) return { name, version, peerRef, isolation, inlineWorkspace: true };
  return offline ? { name, version, peerRef, isolation } : { name, version, peerRef };
}

export function workspacePeer(peer: AcpPeer | null | undefined) {
  return peer?.isolation === "linux-bwrap-workspace-v1"
    || peer?.isolation === "windows-lpac-workspace-v1" || peer?.isolation === "macos-wasi-workspace-v1";
}

export function workspaceAvailable(peer: AcpPeer | null | undefined, caps: readonly string[]) {
  return peer?.isolation !== "linux-bwrap-workspace-v1"
    || (peer.inlineWorkspace === true && ["acp.linuxWorkspace", "acp.document", "acp.workspaceSnapshot"].every((c) => caps.includes(c)));
}

export function peerDescription(peer: AcpPeer) {
  if (peer.isolation === "linux-bwrap-workspace-v1") return "orchestration.acpLinuxWorkspacePeer";
  if (peer.backgroundTreeHistoryResume) {
    return peer.residentResume ? "orchestration.acpTreeHistoryResident" : "orchestration.acpTreeHistoryFirst";
  }
  if (peer.backgroundTreeResume) {
    return peer.residentResume ? "orchestration.acpTreeResidentPeer" : "orchestration.acpTreeFirstPeer";
  }
  if (peer.backgroundHistoryResume) {
    return peer.residentResume ? "orchestration.acpHistoryResidentPeer" : "orchestration.acpHistoryFirstPeer";
  }
  if (peer.backgroundResume) {
    return peer.residentResume ? "orchestration.acpBackgroundResidentPeer" : "orchestration.acpBackgroundResumePeer";
  }
  if (peer.residentResume) return "orchestration.acpResidentPeer";
  if (peer.activeResume) return "orchestration.acpRecoveryPeer";
  if (peer.isolation === "windows-lpac-workspace-v1") return "orchestration.acpWorkspacePeer";
  if (peer.isolation === "macos-wasi-workspace-v1") return "orchestration.acpMacWorkspacePeer";
  if (peer.isolation === "linux-bwrap-text-v1") return "orchestration.acpLinuxPeer";
  if (peer.isolation === "macos-wasi-text-v1") return "orchestration.acpMacPeer";
  return peer.isolation ? "orchestration.acpTextPeer" : "orchestration.acpPeer";
}

export function canPlanPeer(
  agent: string, reference: string | undefined, atomic: boolean, owner: string, configured: AcpPeer | null,
) {
  const isV2 = /^acp-v2(?::|$)/i.test(agent.trim());
  return isV2 ? atomic && owner === "main" && !!reference && reference === configured?.peerRef
    : reference === undefined;
}

// Undefined means that this is not a text-only plan. A null result keeps
// the stale plan cancellable without giving it a new execution identity.
export function textApproval(task: OrchestrationTask | null | undefined, configured: AcpPeer | null) {
  if (!task?.planOnly || task.agentId !== "acp-v2"
    || (task.acpTextPeerRef === undefined && !configured?.isolation)) return undefined;
  return configured?.isolation && task.acpTextPeerRef === configured.peerRef
    && task.requestedScope?.length === 1 && task.requestedScope[0] === "worktree:read" ? configured : null;
}
