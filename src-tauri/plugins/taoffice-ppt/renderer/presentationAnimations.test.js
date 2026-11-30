import { readFileSync } from "node:fs";
import { strFromU8, strToU8, unzipSync, zipSync } from "fflate";
import { describe, expect, it } from "vitest";
import { changeAnimation, readSlideAnimations, slideAnimationKey } from "./presentationAnimations.js";
import { openPresentation, presentationPreviewBytes, savePresentationCopy } from "./presentationPackage.js";
import { slideTransitionKey } from "./presentationTransitions.js";

const fixture = readFileSync("qa-ui-auto-tests/fixtures/taoffice/ppt-review.pptx");
const source = openPresentation(fixture);
const slide = source.slides[0];
const key = slideAnimationKey(slide.path);
const originalXml = (xml) => new DOMParser().parseFromString(xml, "application/xml").documentElement;

describe("PowerPoint object animations", () => {
  it.each(["appear", "fade", "fly", "zoom"])("writes %s with valid timing and only changes the requested slide", (effect) => {
    const entries = changeAnimation([], "3", effect);
    const saved = openPresentation(savePresentationCopy(source, new Map([[key, entries]])));
    const updated = originalXml(saved.slides[0].xml);
    expect(readSlideAnimations(saved.slides[0].xml)).toEqual({ editable: true, entries });
    const ns = updated.namespaceURI;
    const timing = updated.getElementsByTagNameNS(ns, "timing")[0];
    const ids = Array.from(timing.getElementsByTagNameNS(ns, "cTn"), (node) => node.getAttribute("id"));
    expect(new Set(ids).size).toBe(ids.length);
    expect(Array.from(timing.getElementsByTagNameNS(ns, "spTgt"), (node) => node.getAttribute("spid")))
      .toEqual(Array(effect === "appear" ? 1 : effect === "fade" ? 2 : 3).fill("3"));
    timing.remove();
    expect(updated.isEqualNode(originalXml(slide.xml))).toBe(true);
    for (const [path, bytes] of Object.entries(source.parts)) {
      if (path !== slide.path) expect(saved.parts[path], path).toEqual(bytes);
    }
  });

  it("retains the click order through a replacement and a save with a transition", () => {
    const initial = changeAnimation(changeAnimation([], "3", "fade"), "4", "appear");
    const next = changeAnimation(initial, "3", "fly");
    expect(next.map(({ shape, effect }) => [shape, effect])).toEqual([["3", "fly"], ["4", "appear"]]);
    const edits = new Map([[key, next], [slideTransitionKey(slide.path), "push"]]);
    const saved = openPresentation(savePresentationCopy(source, edits));
    expect(saved.slides[0].transition).toBe("push");
    expect(readSlideAnimations(saved.slides[0].xml).entries).toEqual(next);
    const cleared = openPresentation(savePresentationCopy(saved, new Map([[key, []]])));
    expect(cleared.slides[0].transition).toBe("push");
    expect(readSlideAnimations(cleared.slides[0].xml)).toEqual({ editable: true, entries: [] });
    expect(changeAnimation(next, "3", "none")).toEqual([next[1]]);
  });

  it("keeps unsupported timing intact during unrelated edits and rejects changes to that timing", () => {
    const entries = changeAnimation([], "3", "fade");
    const archive = unzipSync(savePresentationCopy(source, new Map([[key, entries]])));
    const xml = strFromU8(archive[slide.path]).replace('nodeType="clickEffect"', 'nodeType="withEffect"');
    archive[slide.path] = strToU8(xml);
    const advanced = openPresentation(zipSync(archive));
    expect(readSlideAnimations(xml)).toEqual({ editable: false, entries: [] });
    expect(() => savePresentationCopy(advanced, new Map([[key, []]]))).toThrow(/unsupported animation timing/);
    const updated = openPresentation(savePresentationCopy(advanced, new Map([[slideTransitionKey(slide.path), "push"]])));
    expect(updated.slides[0].xml.replace('<p:transition><p:push dir="l"/></p:transition>', "")).toBe(xml);
  });

  it("hides only future objects in the playback copy and refuses a missing target in the saved file", () => {
    const entries = changeAnimation([], "3", "appear");
    const edits = new Map([[key, entries]]);
    const hidden = openPresentation(presentationPreviewBytes(source, edits, { path: slide.path, hidden: new Set(["3"]) }));
    expect(hidden.slides[0].visible).not.toContain("Pilot moves with approval");
    expect(hidden.slides[0].visible).toContain("Quarterly review");
    expect(hidden.parts[source.slides[1].path]).toEqual(source.parts[source.slides[1].path]);
    const saved = openPresentation(savePresentationCopy(source, edits));
    expect(saved.slides[0].visible).toContain("Pilot moves with approval");
    expect(() => savePresentationCopy(source, new Map([[key, changeAnimation([], "99", "fly")]]))).toThrow(/distinct shape/);
  });
});
