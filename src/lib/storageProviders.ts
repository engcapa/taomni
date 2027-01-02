import type { DatasetKind, Protection, StorageStatus } from "./storage";

export type RecoveryMode = "independent" | "managed";
export interface ProviderDescriptor {
  id: string;
  labelKey: string;
  available: boolean;
  reasonCode?: string;
  locationKind: string;
  capabilities: Partial<Record<DatasetKind | "files", RecoveryMode[]> & {
    protection: Protection[];
    browse: boolean;
    devices: boolean;
    links: boolean;
    history: boolean;
  }>;
}

export const feishu: ProviderDescriptor = {
  id: "feishu", labelKey: "centralStorage.feishu", available: true, locationKind: "folder",
  capabilities: {
    notes: ["independent", "managed"], totp: ["independent", "managed"], files: ["independent", "managed"],
    protection: ["encrypted", "original"], browse: true, devices: true, links: true, history: true,
  },
};

export type Connection = StorageStatus["connections"][number];

export function providerOf(c: Connection) {
  return c.providerId ?? (typeof c.account === "string" && typeof c.registered === "boolean" ? feishu.id : "");
}

// An empty registry explicitly disables writes. Only a missing field is legacy.
export function registry(status: StorageStatus) {
  const providers = status.providers === undefined ? [feishu] : [...status.providers];
  for (const c of status.connections) {
    const id = providerOf(c);
    if (!providers.some((p) => p.id === id)) {
      providers.push({ id, labelKey: "centralStorage.PROVIDER_UNAVAILABLE", available: false, locationKind: "", capabilities: {} });
    }
  }
  return providers;
}

export function supports(provider: ProviderDescriptor | undefined, scope: DatasetKind | "files", mode: RecoveryMode, protection?: Protection) {
  const caps = provider?.capabilities;
  return !!(provider?.available && provider.locationKind === "folder" && caps?.browse && caps[scope]?.includes(mode)
    && (mode !== "managed" || (caps.devices && protection !== "original"))
    && (!protection || caps.protection?.includes(protection)));
}

export function preferred(status: StorageStatus, provider?: string) {
  const choices = status.connections.filter((c) => !provider || providerOf(c) === provider);
  const items = [...(status.datasets ?? []), ...status.spaces, ...(status.stores ?? [])];
  return choices.find((c) => c.registered && items.some((item) => item.connection === c.id)) ??
    choices.find((c) => items.some((item) => item.connection === c.id)) ?? choices[0];
}
