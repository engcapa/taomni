import { encoder, parseXml, PRESENTATION_NS } from "./presentationOpc.js";
import { shapeIdentity, slideShapeFrames, slideShapes } from "./presentationTransforms.js";

const namespaces = [...PRESENTATION_NS];
const presets = {
  appear: { id: "1", subtype: "0", duration: 1 },
  fade: { id: "10", subtype: "0", duration: 500 },
  fly: { id: "2", subtype: "4", duration: 500 },
  zoom: { id: "23", subtype: "272", duration: 500 },
};
export const slideAnimationEffects = Object.keys(presets);
export const slideAnimationKey = (path) => "slide/animations/" + path;
const maxAnimations = 64;
const defaultAnimations = { editable: true, entries: [] };
const unsupportedAnimations = { editable: false, entries: [] };
const idIsValid = (id) => /^[1-9]\d{0,9}$/u.test(id ?? "") && Number(id) <= 0xffffffff;
const condition = (delay) => `<p:stCondLst><p:cond delay="${delay}"/></p:stCondLst>`;

function target(shape) {
  return `<p:tgtEl><p:spTgt spid="${shape}"/></p:tgtEl>`;
}

function attribute(name) {
  return `<p:attrNameLst><p:attrName>${name}</p:attrName></p:attrNameLst>`;
}

function tween(id, shape, duration, name, start, end) {
  return `<p:anim calcmode="lin" valueType="num"><p:cBhvr additive="base">
    <p:cTn id="${id}" dur="${duration}" fill="hold"/>${target(shape)}${attribute(name)}</p:cBhvr>
    <p:tavLst><p:tav tm="0"><p:val><p:strVal val="${start}"/></p:val></p:tav>
    <p:tav tm="100000"><p:val><p:strVal val="${end}"/></p:val></p:tav></p:tavLst></p:anim>`;
}

function entrance(entry, nextId) {
  const { shape, effect, duration } = entry;
  const { id, subtype } = presets[effect];
  const click = nextId();
  const sequence = nextId();
  const entranceId = nextId();
  const show = `<p:set><p:cBhvr><p:cTn id="${nextId()}" dur="1" fill="hold">${condition(0)}</p:cTn>
    ${target(shape)}${attribute("style.visibility")}</p:cBhvr><p:to><p:strVal val="visible"/></p:to></p:set>`;
  let motion = "";
  if (effect === "fade") {
    motion = `<p:animEffect transition="in" filter="fade"><p:cBhvr>
      <p:cTn id="${nextId()}" dur="${duration}"/>${target(shape)}</p:cBhvr></p:animEffect>`;
  } else if (effect === "fly") {
    motion = tween(nextId(), shape, duration, "ppt_x", "#ppt_x", "#ppt_x")
      + tween(nextId(), shape, duration, "ppt_y", "1+#ppt_h/2", "#ppt_y");
  } else if (effect === "zoom") {
    motion = tween(nextId(), shape, duration, "ppt_w", "2/3*#ppt_w", "#ppt_w")
      + tween(nextId(), shape, duration, "ppt_h", "2/3*#ppt_h", "#ppt_h");
  }
  return `<p:par><p:cTn id="${click}" fill="hold">${condition("indefinite")}<p:childTnLst>
    <p:par><p:cTn id="${sequence}" fill="hold">${condition(0)}<p:childTnLst>
      <p:par><p:cTn id="${entranceId}" presetID="${id}" presetClass="entr" presetSubtype="${subtype}"
        fill="hold" nodeType="clickEffect">${condition(0)}<p:childTnLst>${show}${motion}</p:childTnLst></p:cTn></p:par>
    </p:childTnLst></p:cTn></p:par>
  </p:childTnLst></p:cTn></p:par>`;
}

function timingNode(namespace, entries) {
  let id = 2;
  const effects = entries.map((entry) => entrance(entry, () => ++id)).join("");
  const nav = (direction, event) => `<p:${direction}CondLst><p:cond evt="${event}" delay="0">
    <p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:${direction}CondLst>`;
  const xml = `<p:timing xmlns:p="${namespace}"><p:tnLst><p:par>
    <p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"><p:childTnLst>
      <p:seq concurrent="1" nextAc="seek"><p:cTn id="2" dur="indefinite" nodeType="mainSeq">
        <p:childTnLst>${effects}</p:childTnLst></p:cTn>${nav("prev", "onPrev")}${nav("next", "onNext")}
      </p:seq></p:childTnLst>
    </p:cTn></p:par></p:tnLst></p:timing>`;
  return parseXml(encoder.encode(xml), "timing", namespaces);
}

function signature(element) {
  const attrs = Array.from(element.attributes)
    .filter((attr) => attr.namespaceURI !== "http://www.w3.org/2000/xmlns/"
      && !(element.localName === "cTn" && attr.name === "id"))
    .map((attr) => [attr.namespaceURI, attr.localName, attr.value]).sort();
  const children = Array.from(element.childNodes).flatMap((node) => {
    if (node.nodeType === 1) return [signature(node)];
    if (node.nodeType === 3 && node.textContent.trim()) return [node.textContent];
    return [];
  });
  return [element.namespaceURI, element.localName, attrs, children];
}

function directTiming(root) {
  const all = root.getElementsByTagNameNS(root.namespaceURI, "timing");
  if (!all.length) return null;
  return all.length === 1 && all[0].parentElement === root ? all[0] : false;
}

function readTiming(timing) {
  if (timing === null) return defaultAnimations;
  if (!timing) return unsupportedAnimations;
  const ns = timing.namespaceURI;
  const nodes = Array.from(timing.getElementsByTagNameNS(ns, "cTn"));
  const ids = nodes.map((node) => node.getAttribute("id"));
  if (!ids.every(idIsValid) || new Set(ids).size !== ids.length) return unsupportedAnimations;
  const effects = nodes.filter((node) => node.getAttribute("nodeType") === "clickEffect");
  if (effects.length > maxAnimations) return unsupportedAnimations;
  const entries = effects.map((node) => {
    const effect = slideAnimationEffects.find((name) => presets[name].id === node.getAttribute("presetID"));
    const shape = node.getElementsByTagNameNS(ns, "spTgt")[0]?.getAttribute("spid");
    const duration = effect === "appear" ? 1 : Number(node.getElementsByTagNameNS(ns, "cTn")[1]?.getAttribute("dur"));
    return { shape, effect, duration };
  });
  if (!entries.every(validEntry) || new Set(entries.map(({ shape }) => shape)).size !== entries.length) {
    return unsupportedAnimations;
  }
  if (!entries.length) {
    const empty = parseXml(encoder.encode(`<p:timing xmlns:p="${ns}"><p:tnLst><p:par>
      <p:cTn id="1" dur="indefinite" restart="never" nodeType="tmRoot"/></p:par></p:tnLst></p:timing>`), "timing", namespaces);
    return JSON.stringify(signature(empty)) === JSON.stringify(signature(timing)) ? defaultAnimations : unsupportedAnimations;
  }
  // Additional effects, paragraph builds, triggers and custom timing need a compatible editor.
  if (JSON.stringify(signature(timingNode(ns, entries))) !== JSON.stringify(signature(timing))) return unsupportedAnimations;
  return { editable: true, entries };
}

function validEntry({ shape, effect, duration }) {
  return idIsValid(shape) && Object.hasOwn(presets, effect) && Number.isInteger(duration) && duration > 0 && duration <= 60_000;
}

export function readSlideAnimations(xml) {
  const root = parseXml(encoder.encode(xml), "sld", namespaces);
  return readTiming(directTiming(root));
}

export function changeAnimation(entries, shape, effect) {
  const original = entries.find((entry) => entry.shape === shape);
  if ((original?.effect ?? "none") === effect) return entries;
  if (effect === "none") return entries.filter((entry) => entry.shape !== shape);
  const replacement = { shape, effect, duration: presets[effect].duration };
  return original ? entries.map((entry) => entry === original ? replacement : entry) : [...entries, replacement];
}

export function patchSlideAnimations(xml, presentation, entries) {
  if (entries == null) return xml;
  const root = parseXml(encoder.encode(xml), "sld", namespaces);
  const timing = directTiming(root);
  if (!readTiming(timing).editable) throw new Error("The original slide uses unsupported animation timing.");
  const targets = new Set(slideShapeFrames(root, presentation).map(({ id }) => id));
  if (!Array.isArray(entries) || entries.length > maxAnimations
    || new Set(entries.map(({ shape }) => shape)).size !== entries.length
    || !entries.every((entry) => validEntry(entry) && targets.has(entry.shape))) {
    throw new Error("Choose a supported effect and a distinct shape on the current slide.");
  }
  if (timing) timing.remove();
  if (entries.length) {
    const next = root.ownerDocument.importNode(timingNode(root.namespaceURI, entries), true);
    const extensions = Array.from(root.children).find((node) => node.namespaceURI === root.namespaceURI && node.localName === "extLst");
    root.insertBefore(next, extensions ?? null);
  }
  return new XMLSerializer().serializeToString(root);
}

export function hideAnimatedShapes(xml, hidden) {
  if (!hidden?.size) return xml;
  const root = parseXml(encoder.encode(xml), "sld", namespaces);
  for (const shape of slideShapes(root)) {
    if (hidden.has(shapeIdentity(shape)?.getAttribute("id"))) shape.remove();
  }
  return new XMLSerializer().serializeToString(root);
}
