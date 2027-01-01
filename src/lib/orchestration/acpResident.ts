/** No raw request IDs, credentials, approval contents or continuation handles. */
export interface ResidentDelivery {
  generation: string;
  runId: string;
  taskId: string;
  dispatchId: string;
  attempt: number;
  waiting: number;
  recorded: number;
  written: number;
  recovered: number;
  uncertain: number;
  blocked: number;
}

interface Task {
  id: string;
  runId: string;
  state: string;
  activeDispatchId?: string | null;
  dispatchState?: string | null;
  attemptCount: number;
  agentId: string;
  slotHeld?: boolean | null;
  planOnly?: boolean;
  acpResident?: ResidentDelivery;
  codexResident?: ResidentDelivery;
  claudeResident?: ResidentDelivery;
  acpRecovery?: string;
  acpInterruption?: string;
}

// Read-only counterpart of provider_label::parse. Rust trims Unicode
// whitespace, folds only ASCII and splits once, preserving model namespaces.
const trim = (s: string) => s.replace(/^\p{White_Space}+|\p{White_Space}+$/gu, "");
const model = (s: string) => !!s && !s.startsWith("-")
  && !/[\p{White_Space}\p{Cc}\p{Cs}\u200b-\u200f\u202a-\u202e\u2066-\u2069\ufeff]/u.test(s);

function residentAdapter(id: string) {
  const label = trim(id).replace(/[A-Z]/g, (c) => c.toLowerCase());
  const colon = label.indexOf(":");
  if (colon >= 0) {
    if (!model(trim(label.slice(colon + 1)))) return;
    const provider = trim(label.slice(0, colon));
    if (["claude", "claude-code", "claude code"].includes(provider)) return "claude";
    if (["codex", "openai-codex"].includes(provider)) return "codex";
    if (["acp", "gemini"].includes(provider)) return "acp";
    return;
  }
  if (["acp", "acp-gemini", "acp · gemini", "gemini", "acp-v1", "acp v1"].includes(label)) return "acp";
  if (["claude", "claude-code", "claude code"].includes(label)) return "claude";
  // canonical() also recognizes the historical source alias openai-codex.
  if (["codex", "openai codex", "openai-codex"].includes(label)) return "codex";
  if (!model(label)) return;
  if (/^claude-.+/.test(label)) return "claude";
  if (/^gemini-.+/.test(label)) return "acp";
  if (/^(?:codex-.+|(?:gpt-5|o[34])(?:$|-.+|\.[0-9]))/.test(label)) return "codex";
}

export function currentResidentAttempt(task: Task) {
  return (task.state === "running" || task.state === "waiting_input")
    && task.dispatchState === "active" && task.slotHeld === true && !!task.activeDispatchId;
}

// Count recovery only after a pipe receipt. A new task attempt cannot
// inherit the prior process's pending decisions or completion receipts.
export function residentDelivery(task: Task, generation: string): ResidentDelivery | null {
  const codex = task.codexResident !== undefined;
  const claude = task.claudeResident !== undefined;
  const sources = [task.acpResident, task.codexResident, task.claudeResident];
  if (sources.filter((entry) => entry !== undefined).length !== 1) return null;
  const data = task.claudeResident ?? task.codexResident ?? task.acpResident;
  if (!data || typeof data !== "object" || Array.isArray(data) || Object.keys(data).length !== 11
    || task.planOnly || task.acpRecovery !== undefined || task.acpInterruption !== undefined
    || typeof task.agentId !== "string"
    || residentAdapter(task.agentId) !== (claude ? "claude" : codex ? "codex" : "acp")
    || !generation || generation !== data.generation || !data.runId || data.runId !== task.runId
    || !data.taskId || data.taskId !== task.id || typeof data.dispatchId !== "string" || !data.dispatchId.trim()
    || !Number.isSafeInteger(data.attempt) || data.attempt !== task.attemptCount || data.attempt < 1) return null;
  const counts = [data.waiting, data.recorded, data.written, data.recovered, data.uncertain, data.blocked];
  if (!counts.every((n) => Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff)
    || data.recovered > data.written || !counts.some(Boolean)) return null;
  const terminal = ["failed", "cancelled", "completed", "circuit_broken"].includes(task.state);
  if (task.activeDispatchId === data.dispatchId && currentResidentAttempt(task)) return data;
  if (data.waiting || data.recorded) return null;
  // retry_task clears the dispatch but keeps attempt_count until claim.
  // Only an explicit empty LEFT JOIN can prove this interval.
  if (task.state === "ready") {
    return task.activeDispatchId === null && task.dispatchState === null && task.slotHeld === null ? data : null;
  }
  if (task.activeDispatchId == null) return terminal && !task.slotHeld ? data : null;
  if (task.activeDispatchId !== data.dispatchId) return null;
  // on_provider_idle releases a slot without settling the dispatch.
  const idle = task.dispatchState === "active" && task.slotHeld === false
    && (task.state === "running" || task.state === "waiting_input");
  return idle || task.dispatchState === "stopping" || task.dispatchState === "fenced" ? data : null;
}
