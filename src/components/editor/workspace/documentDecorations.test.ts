import { describe, expect, it } from "vitest";
import {
  clearDecorations,
  currentDecorationSource,
  decorationsForFile,
  publishDecorations,
  type DecorationsByGroup,
} from "./documentDecorations";
import type { OpenFileViewModel } from "./editorGroupTypes";

const first = {
  key: "report", ref: { kind: "root", rootId: "home", path: "report.txt" },
  path: "/test/report.txt", title: "report.txt", subtitle: "report.txt", languagePath: "report.txt",
  text: "Public", savedText: "Public", eol: "LF", hash: "original", mtime: 1, size: 6,
  loading: false, saving: false, dirty: false, documentRevision: 1, openInstanceId: 12, error: null,
} satisfies OpenFileViewModel;

describe("workspace decoration ownership", () => {
  it("binds deferred values to the producing document, including after close and reopen", () => {
    const values = ["mark"];
    const publish = publishDecorations("primary", first, values);
    const html = { ...first, key: "page" };
    const reopened = { ...first, openInstanceId: 13 };
    const next = publish({});
    expect(decorationsForFile(next.primary, first)).toBe(values);
    expect(decorationsForFile(next.primary, html)).toEqual([]);
    expect(decorationsForFile(next.primary, reopened)).toEqual([]);
    expect(decorationsForFile(next.primary, { ...first, loading: true })).toEqual([]);
    expect(decorationsForFile(next.primary, null)).toEqual([]);
    expect(next.primary).toEqual({ key: "report", openInstanceId: 12, values });
    expect(publish(next)).toBe(next);
    expect(decorationsForFile(publishDecorations("primary", reopened, values)(next).primary, reopened)).toBe(values);
  });

  it("keeps one split's values when the other changes or clears", () => {
    const current: DecorationsByGroup<string> = {};
    const one = publishDecorations("primary", first, ["first"])(current);
    const two = publishDecorations("secondary", first, ["second"])(one);
    expect(decorationsForFile(two.secondary, first)).toEqual(["second"]);
    expect(decorationsForFile(two.primary, first)).toEqual(["first"]);
    const cleared = clearDecorations("primary")(two);
    expect(cleared.secondary).toBe(two.secondary);
    expect(cleared.primary).toBeUndefined();
    expect(clearDecorations("primary")(cleared)).toBe(cleared);
    expect(publishDecorations<string>("secondary", first, [])(cleared)).toEqual({});
  });

  it("preserves mapped marks during edits and rejects replies from older edits or instances", () => {
    const owner = publishDecorations("primary", first, [1, 2])({}).primary;
    const edited = { ...first, text: "public", documentRevision: 2 };
    expect(decorationsForFile(owner, edited)).toEqual([1, 2]);
    expect(currentDecorationSource(first, { ...first, saving: true })).toBe(true);
    expect(currentDecorationSource(first, undefined)).toBe(false);
    for (const change of [
      { text: "other" }, { documentRevision: 2 }, { openInstanceId: 13 },
      { key: "page" }, { loading: true }, { openInstanceId: undefined },
    ]) {
      expect(currentDecorationSource(first, { ...first, ...change })).toBe(false);
    }
  });
});
