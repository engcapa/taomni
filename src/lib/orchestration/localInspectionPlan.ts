export const inspectionAgent = "Taomni Built-in";

export function canPlanInspection(windowLabel: string, capabilities: readonly string[]) {
  // Linux advertises local.inspect. Only run.plan from desktop:main
  // prepares the immutable repository and commit used by that inspector.
  return windowLabel === "main" && capabilities.includes("run.plan") && capabilities.includes("local.inspect");
}

const encoder = new TextEncoder();

// Match orchestration/local.rs after the store trims the wire fields.
// Core still owns filesystem access, canonical paths and Git validation.
export function inspectionPath(projectId: string) {
  const path = projectId.trim();
  if (!path.startsWith("/")) return "orchestration.localPath";
  if (path.includes(":")) return "orchestration.localPathColon";
  if (/[\u0000\ud800-\udfff]/u.test(path)) return "orchestration.localPathInvalid";
  if (path.length > 4096 || encoder.encode(path).byteLength > 4096) return "orchestration.localPathLength";
}

export function validInspectionBase(baseRef: string) {
  const ref = baseRef.trim();
  return !ref.startsWith("-") && /^[A-Za-z0-9._/-]{1,1024}$/.test(ref);
}
