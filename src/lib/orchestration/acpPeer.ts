/** Host-selected identity only. No executable or provider arguments cross the UI. */
export interface AcpPeer {
  name: string;
  version: string;
  peerRef: string;
}

export function readAcpPeer(value: unknown): AcpPeer | null {
  if (!value || typeof value !== "object") return null;
  const { name, version, peerRef } = value as Partial<AcpPeer>;
  const valid = (label: unknown): label is string => typeof label === "string"
    && /^[a-zA-Z0-9][a-zA-Z0-9_.+-]{0,95}$/.test(label);
  if (Object.keys(value).length !== 3 || !valid(name) || !valid(version)
    || typeof peerRef !== "string" || !/^[a-f0-9]{64}$/.test(peerRef)) return null;
  return { name, version, peerRef };
}

export function canPlanPeer(
  agent: string, reference: string | undefined, atomic: boolean, owner: string, configured: AcpPeer | null,
) {
  const isV2 = /^acp-v2(?::|$)/i.test(agent.trim());
  return isV2 ? atomic && owner === "main" && !!reference && reference === configured?.peerRef
    : reference === undefined;
}
