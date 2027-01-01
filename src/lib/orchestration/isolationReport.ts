import { isTauriRuntime } from "../runtime";

type Level = "supported" | "unsupported" | "unverified";

export interface Probe {
  platform: string;
  processTreeControl: Level;
  filesystemSandbox: Level;
  networkIsolation: Level;
  evidenceVersion: string;
  notes?: string[];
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
interface Mounts {
  worktree: boolean;
  hidden: boolean;
  readOnly: boolean;
  cleaned: boolean;
}

export interface IsolationReport { probe: Probe; helper?: Helper; mounts?: Mounts }

// This is the OS of the running Core build, including under emulation.
// Execution still requires the executor's independent capabilities.
export function isolationTargetOS(platform: string) {
  return /^(windows|macos|linux)-(?:x86_64|aarch64)$/.exec(platform)?.[1];
}

function exact(value: unknown, keys: string[]) {
  return !!value && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).length === keys.length && keys.every((key) => Object.hasOwn(value, key));
}

export function validIsolation(report?: IsolationReport): report is IsolationReport {
  const probe = report?.probe;
  if (!probe || !exact(probe, ["platform", "evidenceVersion", "processTreeControl", "filesystemSandbox",
    "networkIsolation", ...(probe.notes === undefined ? [] : ["notes"])])
    || (probe.notes !== undefined && (!Array.isArray(probe.notes) || !probe.notes.every((s) => typeof s === "string")))
    || ![probe.platform, probe.evidenceVersion].every((s) =>
    typeof s === "string" && /^[a-zA-Z0-9._-]{1,64}$/.test(s))
    || ![probe.filesystemSandbox, probe.processTreeControl, probe.networkIsolation]
      .every((level) => ["supported", "unsupported", "unverified"].includes(level))) return false;
  const { platform, evidenceVersion, filesystemSandbox, networkIsolation, processTreeControl } = probe;
  const levels = [filesystemSandbox, networkIsolation, processTreeControl];
  const mounts = report?.mounts;
  if (evidenceVersion === "probe.linux-bwrap.v4" || mounts !== undefined) {
    const linux = evidenceVersion === "probe.linux-bwrap.v4"
      ? isolationTargetOS(platform) === "linux"
      : evidenceVersion === "example-only" && !isTauriRuntime() && platform === "linux-x86_64";
    if (!linux || !exact(report, ["probe", "mounts"]) || !mounts
      || !exact(mounts, ["worktree", "hidden", "readOnly", "cleaned"])
      || processTreeControl !== "unverified" || levels.includes("unsupported")) return false;
    const checks = [mounts.worktree, mounts.hidden, mounts.readOnly, mounts.cleaned];
    // Without the receipt written on the worktree the other two
    // namespace results are unavailable. Cleanup is checked on the host.
    return checks.every((ok) => typeof ok === "boolean")
      && (mounts.worktree || (!mounts.hidden && !mounts.readOnly))
      && (filesystemSandbox === "supported") === checks.every(Boolean);
  }
  if (evidenceVersion !== "windows.lpac.v1" && evidenceVersion !== "macos.app-sandbox.v1") {
    if (report?.helper !== undefined || !exact(report, ["probe"])) return false;
    // The passive host description cannot establish isolation. Only the
    // active bwrap controls may independently confirm mounts and networking.
    if (evidenceVersion === "probe.v2") return levels.every((value) => value === "unverified");
    if (evidenceVersion === "probe.linux-bwrap.v3" || evidenceVersion === "example-only") {
      const platformMatches = evidenceVersion === "example-only" ? !isTauriRuntime() && platform === "linux-x86_64"
        : isolationTargetOS(platform) === "linux";
      return platformMatches && processTreeControl === "unverified" && !levels.includes("unsupported");
    }
    return !levels.includes("supported");
  }
  const helper = report?.helper;
  if (!exact(report, ["probe", "helper"]) || !helper || helper.kind !== evidenceVersion
    || !levels.every((value) => value === "unverified")) return false;
  const controls = helper.kind === "windows.lpac.v1" ? ["job", "restrictedToken"] : ["processGroup", "sandbox"];
  if (!exact(helper, ["kind", "allowedRead", "deniedRead", "deniedWrite", "deniedLoopback",
    "cleaned", "complete", ...controls])) return false;
  const checks = [helper.allowedRead, helper.deniedRead, helper.deniedWrite, helper.deniedLoopback, helper.cleaned];
  if (helper.kind === "windows.lpac.v1") {
    if (isolationTargetOS(platform) !== "windows" || "sandbox" in helper || "processGroup" in helper) return false;
    checks.push(helper.job, helper.restrictedToken);
  } else {
    // Earlier macOS reports omitted the architecture. Never infer one.
    if ((platform !== "macos" && isolationTargetOS(platform) !== "macos")
      || "job" in helper || "restrictedToken" in helper) return false;
    checks.push(helper.processGroup, helper.sandbox);
  }
  return checks.every((ok) => typeof ok === "boolean") && helper.complete === checks.every(Boolean);
}
