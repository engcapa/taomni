import DOMPurify from "dompurify";

export const LABEL_TAGS = ["b", "strong", "i", "em", "u", "s", "strike", "sub", "sup", "font", "span", "div", "p", "br", "pre", "h1", "h2", "h3", "h4", "ul", "ol", "li", "table", "tbody", "tr", "td", "th"];
const LABEL_STYLES = ["color", "background-color", "font-family", "font-size", "font-style", "font-weight", "line-height", "text-align", "text-decoration", "vertical-align", "white-space", "padding", "margin"];
export const LABEL_ATTRIBUTES = ["style", "color", "face", "size", "align", "colspan", "rowspan"];

export function safeDrawioLabel(value: string): string {
  const content = DOMPurify.sanitize(value, { ALLOWED_TAGS: LABEL_TAGS, ALLOWED_ATTR: LABEL_ATTRIBUTES, ALLOW_DATA_ATTR: false, RETURN_DOM_FRAGMENT: true });
  content.querySelectorAll<HTMLElement>("[style]").forEach((element) => {
    const safe = LABEL_STYLES.flatMap((property) => {
      const value = element.style.getPropertyValue(property);
      return value && !/[\\@]|(?:url|image|expression|var)\s*\(/i.test(value) ? [`${property}:${value}`] : [];
    });
    element.style.cssText = safe.join(";");
  });
  const template = document.createElement("template");
  template.content.append(content);
  return template.innerHTML;
}

