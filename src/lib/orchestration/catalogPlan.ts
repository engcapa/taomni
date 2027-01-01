import { catalogPins, type CatalogEntry } from "./agentCatalog";
import { readPtyPresets, type PtyPreset } from "./ptyReview";

export interface CatalogLead {
  value: string;
  disabled: boolean;
}

// Expose only what an operator needs to compare the independent programs.
// The peer binding remains private to the plan and program review.
export interface CatalogProgram {
  version: string;
  maxInputs: number;
  viewport: boolean;
  capture: boolean;
}

// Intersect the actual coordinator menu with declared, pinned catalog rows.
// This projection never selects an agent or grants execution rights.
export function catalogPlan(
  agents: readonly CatalogEntry[], leads: readonly CatalogLead[], programs?: readonly PtyPreset[], held?: string,
) {
  const enabled = new Set(leads.filter((lead) => !lead.disabled && lead.value !== held).map((lead) => lead.value));
  const presets = new Map(readPtyPresets(programs).map((preset) => [preset.id, preset]));
  const listed = new Map<string, CatalogProgram>();
  const choices = new Set<string>();
  for (const row of agents) {
    const pin = catalogPins.get(row.id);
    if (!pin || pin[0] !== row.name || pin[1] !== row.transport || !row.declaredBoundary) continue;
    if (row.transport === "pty") {
      const preset = presets.get(row.id);
      if (!preset || row.support !== "unverified" || row.executionBoundary !== "not_dispatchable") continue;
      listed.set(row.id, {
        version: preset.version,
        maxInputs: preset.maxInputs ?? 1,
        viewport: preset.viewport === true,
        capture: preset.captureBytes === 65536,
      });
      if (enabled.has("pty:" + row.id)) choices.add(row.id);
      continue;
    }
    // A separately configured ACP v2 peer never qualifies the preview.
    if (row.transport === "acp_v2" || row.support !== "supported" || !enabled.has(row.name)) continue;
    const boundary = row.transport === "builtin" ? "local_inspection" : "managed_prerequisites";
    if (row.executionBoundary === boundary) choices.add(row.id);
  }
  return { choices, listed };
}
