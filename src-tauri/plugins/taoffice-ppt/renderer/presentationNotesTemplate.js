import { DOC_RELATIONSHIPS, PRESENTATION_NS } from "./presentationOpc.js";

export const DRAWING_NS = [
  "http://schemas.openxmlformats.org/drawingml/2006/main",
  "http://purl.oclc.org/ooxml/drawingml/main",
];
const [presentation] = PRESENTATION_NS;
const namespaces = `xmlns:p="${presentation}" xmlns:a="${DRAWING_NS[0]}" xmlns:r="${DOC_RELATIONSHIPS[0]}"`;
const group = '<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>';

function placeholder(id, kind, name, position, body) {
  return `<p:sp><p:nvSpPr><p:cNvPr id="${id}" name="${name}"/><p:cNvSpPr/><p:nvPr>
    <p:ph type="${kind}"${kind === "body" ? ' idx="1"' : ""}/></p:nvPr></p:nvSpPr>
    <p:spPr>${position}</p:spPr>${body}</p:sp>`;
}

function content(slideImage, notes) {
  return `<p:cSld><p:spTree>${group}
    ${placeholder(2, "sldImg", "Slide Image", slideImage, "")}
    ${placeholder(3, "body", "Speaker Notes", notes, "<p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>")}
    </p:spTree></p:cSld>`;
}

export const NOTES_SLIDE_TEMPLATE =
  `<p:notes ${namespaces}>${content("", "")}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>`;

function transform(x, y, cx, cy) {
  return `<a:xfrm><a:off x="${x}" y="${y}"/><a:ext cx="${cx}" cy="${cy}"/></a:xfrm>`;
}

// Center both placeholders on the presentation's notes paper, with the slide above the text.
export function notesMasterTemplate(width, height) {
  const margin = Math.round(width * 0.10);
  const contentWidth = width - 2 * margin;
  return `<p:notesMaster ${namespaces}>
    ${content(transform(margin, Math.round(height * 0.08), contentWidth, Math.round(height * 0.38)),
      transform(margin, Math.round(height * 0.52), contentWidth, Math.round(height * 0.38)))}
    <p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2"
      accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>
    </p:notesMaster>`;
}
