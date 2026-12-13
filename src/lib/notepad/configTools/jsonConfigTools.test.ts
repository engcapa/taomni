import { describe, expect, it, vi } from "vitest";
import {
  analyzeJsonSyntax,
  formatJsonDocument,
  isJsonConfigPath,
  isJsoncPath,
  stripJsoncPreservingOffsets,
} from "./jsonConfigTools";

describe("jsonConfigTools (TASK-10)", () => {
  it("detects JSON and JSONC paths and explicit syntax overrides", () => {
    expect(isJsonConfigPath("/atlas/package.json")).toBe(true);
    expect(isJsonConfigPath("/atlas/tsconfig.jsonc")).toBe(true);
    expect(isJsonConfigPath("/atlas/settings.txt", "json")).toBe(true);
    expect(isJsonConfigPath("/atlas/settings.yaml")).toBe(false);
    expect(isJsoncPath("/atlas/tsconfig.jsonc")).toBe(true);
    expect(isJsoncPath("/atlas/package.json")).toBe(false);
  });

  it("analyzes JSON syntax locally with line/column diagnostics and zero network calls", () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch");
    try {
      const valid = analyzeJsonSyntax('{"name":"atlas","version":"1.0.0"}', 3);
      expect(valid).toEqual({ revision: 3, valid: true, diagnostic: null });

      const invalid = analyzeJsonSyntax('{\n  "name": "atlas"\n  "bad": true\n}', 4);
      expect(invalid.valid).toBe(false);
      expect(invalid.revision).toBe(4);
      expect(invalid.diagnostic).not.toBeNull();
      expect(invalid.diagnostic!.line).toBeGreaterThanOrEqual(2);
      expect(invalid.diagnostic!.column).toBeGreaterThanOrEqual(1);

      const empty = analyzeJsonSyntax("   ", 5);
      expect(empty.valid).toBe(false);
      expect(empty.diagnostic?.message).toContain("Empty");

      expect(fetchSpy).not.toHaveBeenCalled();
    } finally {
      fetchSpy.mockRestore();
    }
  });

  it("strips JSONC comments and trailing commas while preserving line numbers and offsets", () => {
    const jsonc = '{\n  // line comment\n  "a": 1, /* block\n  comment */\n  "b": [1, 2,],\n}\n';
    const stripped = stripJsoncPreservingOffsets(jsonc);
    expect(stripped.length).toBe(jsonc.length);
    expect(stripped.split("\n").length).toBe(jsonc.split("\n").length);
    expect(analyzeJsonSyntax(jsonc, 1, { allowComments: true }).valid).toBe(true);
  });

  it("formats valid JSON locally preserving EOL and trailing newline, and rejects invalid JSON safely", () => {
    const formatted = formatJsonDocument('{"b":2,"a":[1,2]}\n', 7);
    expect(formatted).toEqual({
      ok: true,
      revision: 7,
      text: '{\n  "b": 2,\n  "a": [\n    1,\n    2\n  ]\n}\n',
      changed: true,
    });

    const alreadyClean = formatJsonDocument('{\n  "a": 1\n}', 8);
    expect(alreadyClean).toEqual({
      ok: true,
      revision: 8,
      text: '{\n  "a": 1\n}',
      changed: false,
    });

    const crlf = formatJsonDocument('{"a":1}\r\n', 9);
    expect(crlf.ok).toBe(true);
    if (crlf.ok) expect(crlf.text).toBe('{\r\n  "a": 1\r\n}\r\n');

    const bad = formatJsonDocument('{"a": }', 10);
    expect(bad.ok).toBe(false);
    if (!bad.ok) {
      expect(bad.revision).toBe(10);
      expect(bad.line).toBe(1);
    }
  });
});
