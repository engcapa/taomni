import { encoder, parseXml, PRESENTATION_NS } from "./presentationOpc.js";

export const slideHiddenKey = (path) => "hidden/" + path;

export function changeSlideVisibility(xml, hidden) {
  const root = parseXml(encoder.encode(xml), "sld", [...PRESENTATION_NS]);
  if (hidden) root.setAttribute("show", "0");
  else root.removeAttribute("show");
  return new XMLSerializer().serializeToString(root.ownerDocument);
}
