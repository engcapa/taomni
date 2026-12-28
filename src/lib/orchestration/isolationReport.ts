type Level = "supported" | "unsupported" | "unverified";

export interface Probe {
  platform: string;
  processTreeControl: Level;
  filesystemSandbox: Level;
  networkIsolation: Level;
  evidenceVersion: string;
}

const checks = [
  "job", "restrictedToken", "allowedRead", "deniedRead", "deniedWrite", "deniedLoopback", "cleaned",
] as const;
type Helper = Record<(typeof checks)[number], boolean> & { kind: string; complete: boolean };
export interface IsolationReport { probe: Probe; helper?: Helper }

export function validIsolation(report?: IsolationReport): report is IsolationReport {
  const probe = report?.probe;
  if (!probe || ![probe.platform, probe.evidenceVersion].every((s) =>
    typeof s === "string" && /^[a-zA-Z0-9._-]{1,64}$/.test(s))
    || ![probe.filesystemSandbox, probe.processTreeControl, probe.networkIsolation]
      .every((level) => ["supported", "unsupported", "unverified"].includes(level))) return false;
  if (probe.evidenceVersion !== "windows.lpac.v1") return report?.helper === undefined;
  const helper = report?.helper;
  return !!helper && helper.kind === probe.evidenceVersion && probe.platform === "windows-x86_64"
    && probe.processTreeControl === "unverified" && probe.filesystemSandbox === "unverified"
    && probe.networkIsolation === "unverified" && checks.every((key) => typeof helper[key] === "boolean")
    && helper.complete === checks.every((key) => helper[key]);
}
