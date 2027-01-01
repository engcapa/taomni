import { describe, expect, it } from "vitest";
import adapters from "../../../src-tauri/src/orchestration/adapters.rs?raw";
import { catalogPins, filterCatalog, readCatalog } from "./agentCatalog";
import { catalogPlan } from "./catalogPlan";

const codex = {
  id: "codex", name: "Codex", tier: "tier1", transport: "json_rpc", support: "supported",
  executionBoundary: "managed_prerequisites",
};
const cline = {
  id: "cline", name: "Cline", tier: "tier3", transport: "pty", support: "unverified",
  executionBoundary: "not_dispatchable",
};
const legacy = ({ executionBoundary: ignored, ...row }: typeof cline) => {
  expect(ignored).toBeTruthy();
  return row;
};

describe("the external agent catalog", () => {
  it("matches every ID, display name and transport in the Core declaration", () => {
    const [base, additional] = adapters.split("pub fn agent_catalog()")[1].split("let extended:");
    const supported = Array.from(base.matchAll(
      /\(\s*"([^"]+)",\s*"([^"]+)",\s*"(tier[12])",\s*"(\w+)",\s*CapabilityLevel::(Supported|Unverified),\s*\)/gu,
    ), ([, id, name, tier, transport, level]) => ({ id, name, tier, transport, support: level.toLowerCase() }));
    expect(additional).toMatch(/tier:\s*"tier3"/u);
    const other = Array.from(additional.split("];")[0].matchAll(/\("([^"]+)", "([^"]+)"\)/gu),
      ([, id, name]) => ({ id, name, tier: "tier3", transport: "pty", support: "unverified" }));
    const snapshot = [...supported, ...other];
    expect(supported).toHaveLength(5);
    expect(other).toHaveLength(37);
    expect([...catalogPins]).toEqual(snapshot.map(({ id, name, transport }) => [id, [name, transport]]));
    const checked = readCatalog(snapshot.map((entry) => ({
      ...entry,
      executionBoundary: entry.support !== "supported" ? "not_dispatchable"
        : entry.transport === "builtin" ? "local_inspection" : "managed_prerequisites",
    })));
    expect(checked).toHaveLength(42);
    expect(filterCatalog(checked!, "", "all", "tier1").map((row) => row.id)).toEqual([
      "claude-code", "codex", "acp-gemini", "builtin-llm",
    ]);
    expect(filterCatalog(checked!, "", "all", "tier2").map((row) => row.id)).toEqual(["acp-v2-preview"]);
    expect(filterCatalog(checked!, "", "all", "tier3").map((row) => row.id)).toEqual(other.map((row) => row.id));
    expect(filterCatalog(checked!, "", "all", "other")).toEqual([]);
    expect(checked?.filter((entry) => entry.executionBoundary === "managed_prerequisites")
      .map((entry) => entry.id)).toEqual(["claude-code", "codex", "acp-gemini"]);
    expect(checked?.filter((entry) => entry.executionBoundary === "local_inspection").map((entry) => entry.id))
      .toEqual(["builtin-llm"]);
    expect(checked?.filter((entry) => entry.executionBoundary === "not_dispatchable")).toHaveLength(38);
    const programs = other.map(({ id, name }, i) => ({
      id, name, version: "1.0-test", peerRef: (i + 1).toString(16).padStart(64, "0"),
    }));
    const options = snapshot.map(({ name }) => ({ value: name, disabled: false }));
    const routes = programs.map(({ id }) => ({ value: "pty:" + id, disabled: false }));
    const current = [...options, ...routes, { value: "acp-v2", disabled: false }];
    const fixed = ["claude-code", "codex", "acp-gemini", "builtin-llm"];
    expect([...catalogPlan(checked!, options, programs).choices]).toEqual(fixed);
    expect([...catalogPlan(checked!, current, programs).choices]).toEqual([...fixed, ...other.map((row) => row.id)]);
    expect(catalogPlan(checked!, current, programs).listed.size).toBe(37);
    expect([...catalogPlan(checked!, current, [...programs, programs[0]]).choices]).toEqual(fixed);
    expect([...catalogPlan(checked!, [], programs).choices]).toEqual([]);
  });

  it("keeps disabled, unknown, held or undeclared routes out of the reviewed plan", () => {
    const leads = [{ value: "Codex", disabled: false }, { value: "pty:cline", disabled: false }];
    const programs = [{ id: "cline", name: "Cline", version: "1.0-test", peerRef: "f".repeat(64) }];
    const plan = (rows: unknown[]) => catalogPlan(readCatalog(rows)!, leads, programs);
    expect([...plan([codex, cline]).choices]).toEqual(["codex", "cline"]);
    expect(plan([legacy(codex), legacy(cline)]).choices.size).toBe(0);
    expect(plan([{ ...codex, executionBoundary: "not_dispatchable" }, { ...cline, support: "unsupported" }]).choices.size).toBe(0);
    const rows = readCatalog([codex, cline])!;
    const held = catalogPlan(rows, [{ ...leads[0], disabled: true }, leads[1]], programs, "pty:cline");
    expect(held.choices.size).toBe(0);
    expect([...held.listed]).toEqual([["cline", { version: "1.0-test", maxInputs: 1, viewport: false, capture: false }]]);
    const unknown = readCatalog([{ ...codex, id: "other", name: "Unknown", executionBoundary: "not_dispatchable" }])!;
    expect(catalogPlan(unknown, [{ value: "Unknown", disabled: false }]).choices.size).toBe(0);
  });

  it("rejects an invalid or ambiguous list as a whole", () => {
    for (const value of [null, {}, [], [null], [codex, []], [codex, { ...codex }],
      [codex, { ...cline, id: "codex" }], [cline, { ...cline, name: "Other" }],
      [codex, { ...cline, id: "other", name: "Ｃｏｄｅｘ" }],
      [cline, { ...cline, id: "other", name: "Cline" }],
      Array.from({ length: 43 }, (_, i) => ({ ...cline, id: "a" + i, name: "Agent " + i })),
    ]) expect(readCatalog(value)).toBeUndefined();
  });

  it("refuses inconsistent authority and control characters without modifying a valid sibling", () => {
    for (const patch of [
      { id: "Cline" }, { name: "Cline\u202e" }, { name: " Cline" }, { name: null },
      { name: { text: "Cline" } }, { transport: "other" }, { transport: "json_rpc", tier: "tier1" },
      { support: "supported" }, { support: "verified" }, { tier: "tier2" },
      { executionBoundary: null }, { executionBoundary: "local_inspection" },
      { executionBoundary: "managed_prerequisites" },
    ]) expect(readCatalog([codex, { ...cline, ...patch }])).toBeUndefined();
    expect(readCatalog([{ ...codex, id: "acp-v2-preview", name: "ACP v2 Preview" }])).toBeUndefined();
    expect(readCatalog([{ ...codex, id: "qwen-code", name: "Qwen Code" }])).toBeUndefined();
    expect(readCatalog([{ ...codex, support: "unverified" }])).toBeUndefined();
    expect(readCatalog([{ ...codex, executionBoundary: "local_inspection" }])).toBeUndefined();
    expect(readCatalog([{ ...codex, executionBoundary: "not_dispatchable" }])?.[0].executionBoundary)
      .toBe("not_dispatchable");
    expect(readCatalog([codex])?.[0].id).toBe("codex");
  });

  it("keeps legacy descriptions passive and refuses an unregistered managed adapter", () => {
    const old = readCatalog([legacy(codex), { ...legacy(cline), declaredBoundary: true }])!;
    expect(old[0].executionBoundary).toBe("managed_prerequisites");
    expect(old[1].executionBoundary).toBe("not_dispatchable");
    expect(old.every((row) => !row.declaredBoundary)).toBe(true);
    expect(readCatalog([{ ...codex, id: "custom", name: "Other" }])).toBeUndefined();
  });

  it("uses literal terms and preserves Core order and the selected entry", () => {
    const rows = readCatalog([cline, codex])!;
    expect(filterCatalog(rows, " JSON_RPC    CodEX ")).toEqual([rows[1]]);
    expect(filterCatalog(rows, "PTY tier3")).toEqual([rows[0]]);
    expect(filterCatalog(rows, ".*")).toEqual([]);
    expect(filterCatalog(rows, "  ")).toBe(rows);
    expect(rows.map((row) => row.id)).toEqual(["cline", "codex"]);
  });

  it("separates unpinned descriptions even if they claim a known tier or protocol support", () => {
    const foreign = { ...legacy(codex), id: "extra", name: "Additional description" };
    const rows = readCatalog([foreign, legacy(cline), codex])!;
    expect(filterCatalog(rows, "", "all", "tier1")).toEqual([rows[2]]);
    expect(filterCatalog(rows, "", "supported")).toEqual([rows[2]]);
    expect(filterCatalog(rows, "json_rpc", "legacy", "other")).toEqual([rows[0]]);
    expect(filterCatalog(rows, "", "all", "tier2")).toEqual([]);
    expect(filterCatalog(rows, "", "legacy", "tier3")).toEqual([rows[1]]);
    expect(filterCatalog(rows, "line", "not_dispatchable", "tier3")).toEqual([]);
    expect(filterCatalog(rows, "", "all")).toBe(rows);
  });
});
