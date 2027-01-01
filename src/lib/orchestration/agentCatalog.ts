// An adapter description grants no permission to start a process. In
// particular, a malformed row must never enable a separate host check.
export type SupportLevel = "supported" | "unsupported" | "unverified";
type Boundary = "managed_prerequisites" | "local_inspection" | "not_dispatchable";
type Transport = "builtin" | "json_rpc" | "stream_json" | "acp_v1" | "acp_v2" | "pty";

export interface CatalogEntry {
  id: string;
  name: string;
  tier: "tier1" | "tier2" | "tier3";
  transport: Transport;
  support: SupportLevel;
  executionBoundary: Boundary;
  declaredBoundary?: boolean;
}

// The unit contract compares every entry with Core’s 42-row catalog.
export const catalogPins: ReadonlyMap<string, readonly [string, Transport]> = new Map<string, [string, Transport]>([
  ["claude-code", ["Claude Code", "stream_json"]],
  ["codex", ["Codex", "json_rpc"]],
  ["acp-gemini", ["ACP · Gemini", "acp_v1"]],
  ["acp-v2-preview", ["ACP v2 Preview", "acp_v2"]],
  ["builtin-llm", ["Taomni Built-in", "builtin"]],
  ["aider", ["Aider", "pty"]],
  ["amp", ["Amp", "pty"]],
  ["augment", ["Augment", "pty"]],
  ["cline", ["Cline", "pty"]],
  ["continue", ["Continue", "pty"]],
  ["copilot-cli", ["GitHub Copilot CLI", "pty"]],
  ["cody", ["Sourcegraph Cody", "pty"]],
  ["cursor-agent", ["Cursor Agent", "pty"]],
  ["devin-cli", ["Devin CLI", "pty"]],
  ["droid", ["Factory Droid", "pty"]],
  ["goose", ["Goose", "pty"]],
  ["junie", ["Junie", "pty"]],
  ["kilo-code", ["Kilo Code", "pty"]],
  ["kiro", ["Kiro", "pty"]],
  ["mentat", ["Mentat", "pty"]],
  ["opencode", ["OpenCode", "pty"]],
  ["openhands", ["OpenHands", "pty"]],
  ["plandex", ["Plandex", "pty"]],
  ["q-cli", ["Amazon Q CLI", "pty"]],
  ["qwen-code", ["Qwen Code", "pty"]],
  ["roo-code", ["Roo Code", "pty"]],
  ["sweep", ["Sweep", "pty"]],
  ["swe-agent", ["SWE-agent", "pty"]],
  ["tabby-agent", ["Tabby Agent", "pty"]],
  ["trae", ["Trae", "pty"]],
  ["windsurf-cli", ["Windsurf CLI", "pty"]],
  ["zed-agent", ["Zed Agent", "pty"]],
  ["mistral-vibe", ["Mistral Vibe", "pty"]],
  ["deepseek-coder", ["DeepSeek CLI", "pty"]],
  ["kimi-cli", ["Kimi CLI", "pty"]],
  ["glm-code", ["GLM Code", "pty"]],
  ["minimax-agent", ["MiniMax Agent", "pty"]],
  ["doubao-code", ["Doubao Code", "pty"]],
  ["tongyi-lingma", ["Tongyi Lingma", "pty"]],
  ["baidu-comate", ["Comate", "pty"]],
  ["tencent-codebuddy", ["CodeBuddy", "pty"]],
  ["custom-pty", ["Custom PTY Agent", "pty"]],
]);
const knownNames = new Map(Array.from(catalogPins, ([id, [name]]) => [name.toLowerCase(), id]));

// Neither a display label nor an unqualified catalog identifier conveys
// the separate configuration and binding required for a terminal or preview.
const passiveLabels = new Set([...catalogPins]
  .filter(([, [, transport]]) => transport === "pty" || transport === "acp_v2")
  .flatMap(([id, [name]]) => [id, name.toLowerCase()]));

export function isPassiveAgentLabel(value: string) {
  return passiveLabels.has(value.trim().normalize("NFKC").toLowerCase());
}

function parseRow(value: unknown): CatalogEntry | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) return;
  const { id, name, tier, transport, support, executionBoundary } = value as Record<string, unknown>;
  if (typeof id !== "string" || !/^[a-z][a-z0-9-]{0,63}$/.test(id)
    || typeof name !== "string" || !name || name.length > 96 || name.trim() !== name
    || /[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}]/u.test(name)
    || (support !== "supported" && support !== "unsupported" && support !== "unverified")
    || (tier !== "tier1" && tier !== "tier2" && tier !== "tier3")
    || (transport !== "json_rpc" && transport !== "stream_json" && transport !== "acp_v1"
      && transport !== "acp_v2" && transport !== "builtin" && transport !== "pty")) return;
  const pinned = catalogPins.get(id);
  const byName = knownNames.get(name.normalize("NFKC").toLowerCase());
  if ((pinned && (pinned[0] !== name || pinned[1] !== transport)) || (byName && byName !== id)) return;
  const expectedTier = transport === "pty" ? "tier3" : transport === "acp_v2" ? "tier2" : "tier1";
  if (tier !== expectedTier || (support === "supported" && tier !== "tier1")) return;

  // Older Core builds omit executionBoundary. Interpret known protocol levels
  // conservatively and never promote a preview, a PTY label or an unknown peer.
  const allowed: Boundary = !pinned || support !== "supported" ? "not_dispatchable"
    : transport === "builtin" ? "local_inspection" : "managed_prerequisites";
  if (executionBoundary !== undefined && executionBoundary !== allowed && executionBoundary !== "not_dispatchable") return;
  const boundary = executionBoundary === "not_dispatchable" ? executionBoundary : allowed;
  return { id, name, tier, transport, support, executionBoundary: boundary, declaredBoundary: executionBoundary !== undefined };
}

export function readCatalog(value: unknown): CatalogEntry[] | undefined {
  if (!Array.isArray(value) || value.length === 0 || value.length > catalogPins.size) return;
  const ids = new Set<string>();
  const names = new Set<string>();
  const entries: CatalogEntry[] = [];
  for (const candidate of value) {
    const row = parseRow(candidate);
    if (!row || (value.length === catalogPins.size && !catalogPins.has(row.id))) return;
    const name = row.name.normalize("NFKC").toLowerCase();
    if (ids.has(row.id) || names.has(name)) return;
    ids.add(row.id);
    names.add(name);
    entries.push(row);
  }
  return entries;
}

export type CatalogFilter = "all" | SupportLevel | Boundary | "legacy";
export type CatalogTier = "all" | CatalogEntry["tier"] | "other";

// An older Core can describe adapters outside the fixed preset list. Keep
// their names searchable without crediting their claimed tier or support.
export function presetTier(agent: CatalogEntry): Exclude<CatalogTier, "all"> {
  return catalogPins.has(agent.id) ? agent.tier : "other";
}

export function filterCatalog(
  rows: readonly CatalogEntry[], query: string, filter: CatalogFilter = "all", tier: CatalogTier = "all",
) {
  const words = query.toLowerCase().trim().split(/\s+/u).filter(Boolean);
  if (!words.length && filter === "all" && tier === "all") return rows;
  return rows.filter((row) => {
    const level = presetTier(row);
    if (tier !== "all" && level !== tier) return false;
    if (filter === "legacy") {
      if (row.declaredBoundary) return false;
    } else if (filter !== "all") {
      const protocol = level !== "other" && row.support === filter;
      const declared = row.declaredBoundary && row.executionBoundary === filter;
      if (!protocol && !declared) return false;
    }
    const text = [row.id, row.name, level, row.transport].join(" ").toLowerCase();
    return words.every((word) => text.includes(word));
  });
}
