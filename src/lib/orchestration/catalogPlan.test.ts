import { expect, it } from "vitest";
import { catalogPins, readCatalog } from "./agentCatalog";
import { catalogPlan } from "./catalogPlan";
import type { PtyPreset } from "./ptyReview";

const presets = [...catalogPins].filter(([, [, protocol]]) => protocol === "pty")
  .map(([id, [name]], i) => ({ id, name, version: "sample+1", peerRef: (i + 1).toString(16).padStart(64, "0") }));
const rows = readCatalog(presets.map(({ id, name }) => ({
  id, name, transport: "pty", tier: "tier3", support: "unverified", executionBoundary: "not_dispatchable",
})))!;
const leads = presets.map(({ id }) => ({ value: "pty:" + id, disabled: false }));

it("defaults each of the 37 registered programs to the objective only and credits no undeclared display controls", () => {
  const { choices, listed } = catalogPlan(rows, leads, presets);
  expect(listed.size).toBe(37);
  for (const { id, version } of presets) {
    expect(listed.get(id)).toEqual({ version, maxInputs: 1, viewport: false, capture: false });
    expect(choices.has(id)).toBe(true);
  }
  expect(catalogPlan(rows, leads).listed.size).toBe(0);
});

it("keeps per-program limits independent of selection, file checks and host order", () => {
  const programs = presets.map((p, i) => ({
    ...p, maxInputs: 2 + (i % 7), viewport: true as const, ...(i % 3 ? { captureBytes: 65536 as const } : {}),
  }));
  const { choices, listed } = catalogPlan(rows, leads, [...programs].reverse(), "pty:aider");
  expect([...listed.keys()]).toEqual(rows.map((row) => row.id));
  expect(choices.size).toBe(36);
  expect(choices.has("aider")).toBe(false);
  for (const p of programs) {
    expect(listed.get(p.id)).toEqual({
      version: p.version, maxInputs: p.maxInputs, viewport: true, capture: p.captureBytes === 65536,
    });
  }
  programs[0].maxInputs = 8;
  expect(listed.get("aider")).toMatchObject({ maxInputs: 2 });
  expect(JSON.stringify([...listed])).not.toContain("peerRef");
});

it("never treats screen snapshots as proof of follow-up lines or retained history", () => {
  const a = { ...presets[0], viewport: true as const };
  const b = { ...presets[1], viewport: true as const, captureBytes: 65536 as const };
  const c = { ...presets[2], maxInputs: 4 };
  const { listed, choices } = catalogPlan(rows, [], [a, b, c]);
  expect(choices.size).toBe(0);
  expect(listed.get(a.id)).toMatchObject({ maxInputs: 1, viewport: true, capture: false });
  expect(listed.get(b.id)).toMatchObject({ maxInputs: 1, viewport: true, capture: true });
  expect(listed.get(c.id)).toMatchObject({ maxInputs: 4, viewport: false, capture: false });
});

it("drops all configured limits on a mismatched or malformed program without promoting a passive row", () => {
  for (const invalid of [
    { maxInputs: 0 }, { maxInputs: 1 }, { maxInputs: 9 }, { maxInputs: 2.5 }, { maxInputs: null },
    { viewport: false }, { captureBytes: 65536 }, { viewport: true, captureBytes: 65535 },
    { viewport: true, captureBytes: null }, { peerRef: presets[0].peerRef }, { name: "Codex" },
  ]) {
    const value = { ...presets[1], ...invalid } as PtyPreset;
    const result = catalogPlan(rows, leads, [presets[0], value]);
    expect(result.listed.size).toBe(0);
    expect(result.choices.size).toBe(0);
  }
  const partial = rows.slice(0, 3);
  const { listed } = catalogPlan([
    { ...partial[0], declaredBoundary: false }, { ...partial[1], support: "unsupported" }, partial[2],
  ], leads, presets);
  expect([...listed.keys()]).toEqual([partial[2].id]);
});
