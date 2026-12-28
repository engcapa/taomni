type Level = "supported" | "unsupported" | "unverified";

export interface Probe {
  platform: string;
  processTreeControl: Level;
  filesystemSandbox: Level;
  networkIsolation: Level;
  evidenceVersion: string;
}

type Controls = {
  allowedRead: boolean;
  deniedRead: boolean;
  deniedWrite: boolean;
  deniedLoopback: boolean;
  cleaned: boolean;
  complete: boolean;
};
type Helper = Controls & (
  { kind: "windows.lpac.v1"; job: boolean; restrictedToken: boolean } |
  { kind: "macos.app-sandbox.v1"; processGroup: boolean; sandbox: boolean }
);
export interface IsolationReport { probe: Probe; helper?: Helper }

export function validIsolation(report?: IsolationReport): report is IsolationReport {
  const probe = report?.probe;
  if (!probe || ![probe.platform, probe.evidenceVersion].every((s) =>
    typeof s === "string" && /^[a-zA-Z0-9._-]{1,64}$/.test(s))
    || ![probe.filesystemSandbox, probe.processTreeControl, probe.networkIsolation]
      .every((level) => ["supported", "unsupported", "unverified"].includes(level))) return false;
  if (!["windows.lpac.v1", "macos.app-sandbox.v1"].includes(probe.evidenceVersion)) return report?.helper === undefined;
  const helper = report?.helper;
  if (!helper || helper.kind !== probe.evidenceVersion || probe.processTreeControl !== "unverified"
    || probe.filesystemSandbox !== "unverified" || probe.networkIsolation !== "unverified") return false;
  const checks = [helper.allowedRead, helper.deniedRead, helper.deniedWrite, helper.deniedLoopback, helper.cleaned];
  if (helper.kind === "windows.lpac.v1") {
    if (probe.platform !== "windows-x86_64" || "sandbox" in helper || "processGroup" in helper) return false;
    checks.push(helper.job, helper.restrictedToken);
  } else {
    if (probe.platform !== "macos" || "job" in helper || "restrictedToken" in helper) return false;
    checks.push(helper.processGroup, helper.sandbox);
  }
  return checks.every((ok) => typeof ok === "boolean") && helper.complete === checks.every(Boolean);
}
