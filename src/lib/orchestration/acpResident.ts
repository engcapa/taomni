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

function residentAgent(id: string) {
  const label = id.trim().toLowerCase();
  if (/^acp[- ]v/.test(label)) return label === "acp-v1" || label === "acp v1";
  return /^(?:acp(?:[ :-].+)?|gemini(?:[:-].+)?)$/.test(label);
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
    || (claude && !/^claude(?: code|[:-].+)?$/i.test(task.agentId.trim()))
    || (codex && !/^(?:codex|openai[ -]codex|codex[:-].+|gpt-5.*|o[34].*)$/i.test(task.agentId.trim()))
    || (!claude && !codex && !residentAgent(task.agentId))
    || !generation || generation !== data.generation || !data.runId || data.runId !== task.runId
    || !data.taskId || data.taskId !== task.id || typeof data.dispatchId !== "string" || !data.dispatchId.trim()
    || !Number.isSafeInteger(data.attempt) || data.attempt !== task.attemptCount || data.attempt < 1) return null;
  const counts = [data.waiting, data.recorded, data.written, data.recovered, data.uncertain, data.blocked];
  if (!counts.every((n) => Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff)
    || data.recovered > data.written || !counts.some(Boolean)) return null;
  const terminal = ["failed", "cancelled", "completed", "circuit_broken"].includes(task.state);
  if (task.activeDispatchId !== data.dispatchId && !(terminal && task.activeDispatchId == null)) return null;
  if ((data.waiting || data.recorded) && (!["running", "waiting_input"].includes(task.state)
    || task.dispatchState !== "active" || task.slotHeld !== true)) return null;
  return data;
}
