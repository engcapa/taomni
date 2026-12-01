import DOMPurify from "dompurify";

export function sanitizeImageSvg(source: string): string {
  const original = new DOMParser().parseFromString(source, "image/svg+xml");
  if (original.querySelector("parsererror") || original.documentElement.localName !== "svg") {
    throw new Error("Invalid SVG image");
  }
  const sanitized = DOMPurify.sanitize(source, {
    USE_PROFILES: { svg: true, svgFilters: true },
    FORBID_TAGS: ["style", "script", "foreignObject", "image", "use", "feImage", "a", "animate", "animateMotion", "animateTransform", "set"],
    FORBID_ATTR: ["href", "xlink:href", "style", "src", "srcset", "xml:base"],
    ALLOW_DATA_ATTR: false,
    RETURN_DOM_FRAGMENT: true,
  });
  const svg = sanitized.firstElementChild;
  if (svg?.localName !== "svg" || svg.namespaceURI !== "http://www.w3.org/2000/svg") throw new Error("Invalid SVG image");
  for (const element of [svg, ...svg.querySelectorAll("*")]) {
    for (const attribute of Array.from(element.attributes)) {
      // Keep local gradient/clip references, never external CSS resource loads.
      if (/url\s*\(/i.test(attribute.value) && !/^url\(\s*["']?#[\w:.-]+["']?\s*\)$/i.test(attribute.value.trim())) {
        element.removeAttributeNode(attribute);
      }
    }
  }
  return new XMLSerializer().serializeToString(svg);
}
