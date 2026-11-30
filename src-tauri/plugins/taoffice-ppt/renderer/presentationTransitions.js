import { SaxesParser } from "saxes";
import { PRESENTATION_NS } from "./presentationOpc.js";

const EFFECTS = new Set(["fade", "push"]);
const MARKUP_COMPATIBILITY = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const isPresentation = (node, name) => PRESENTATION_NS.has(node?.tag.uri) && node.tag.local === name;
export const slideTransitionKey = (path) => "transition/" + path;

export function readSlideTransition(xml) {
  const parser = new SaxesParser({ xmlns: true });
  const ancestors = [];
  let start;
  let insertion;
  let transition;
  let effect;
  let unsupported = false;
  let hidden = false;
  let prefix = "";
  parser.on("opentagstart", () => { start = xml.lastIndexOf("<", parser.position - 1); });
  parser.on("opentag", (tag) => {
    const parent = ancestors.at(-1);
    const node = { tag, start, openEnd: parser.position };
    if (!ancestors.length) {
      if (tag.prefix) prefix = tag.prefix + ":";
      hidden = ["0", "false"].includes(tag.attributes.show?.value);
    }
    if (ancestors.length === 1 && (isPresentation(node, "timing") || isPresentation(node, "extLst"))) {
      insertion ??= start;
    }
    if (tag.local === "transition") {
      if (ancestors.length === 1 && isPresentation(node, "transition")) {
        if (transition) unsupported = true;
        transition = node;
      } else if (ancestors[1]?.tag.uri === MARKUP_COMPATIBILITY) unsupported = true;
    }
    if (parent && parent === transition && !isPresentation(node, "sndAc") && !isPresentation(node, "extLst")) {
      if (effect || !PRESENTATION_NS.has(tag.uri) || !EFFECTS.has(tag.local)) unsupported = true;
      effect = node;
    }
    ancestors.push(node);
  });
  parser.on("closetag", () => {
    const node = ancestors.pop();
    node.end = parser.position;
    if (!ancestors.length) insertion ??= xml.lastIndexOf("</", parser.position - 1);
  });
  parser.on("doctype", () => { throw new Error("Presentation XML cannot declare a document type."); });
  parser.write(xml).close();
  return { prefix, insertion, transition, effect, hidden, value: unsupported ? "other" : effect?.tag.local ?? "none" };
}

export function changeSlideTransition(xml, value) {
  if (value !== "none" && !EFFECTS.has(value)) throw new Error("Choose a supported slide transition.");
  const { value: previous, prefix, insertion, transition, effect } = readSlideTransition(xml);
  if (previous === value) return xml;
  if (previous === "other") throw new Error("The original slide transition uses unsupported features.");
  const effectPrefix = transition ? (transition.tag.prefix ? transition.tag.prefix + ":" : "") : prefix;
  const effectTag = value === "none" ? "" : "<" + effectPrefix + value + (value === "push" ? ' dir="l"' : "") + "/>";
  const replace = (start, end, text) => xml.slice(0, start) + text + xml.slice(end);
  const name = prefix + "transition";
  if (effect) return replace(effect.start, effect.end, effectTag);
  if (!transition) return replace(insertion, insertion, "<" + name + ">" + effectTag + "</" + name + ">");
  if (!transition.tag.isSelfClosing) return replace(transition.openEnd, transition.openEnd, effectTag);
  return replace(transition.openEnd - 2, transition.openEnd, ">" + effectTag + "</" + transition.tag.name + ">");
}
