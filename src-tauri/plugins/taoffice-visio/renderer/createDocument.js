import { strToU8, zipSync } from "fflate";

const visio = "http://schemas.microsoft.com/office/visio/2012/main";
const officeRelationships = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const visioRelationships = "http://schemas.microsoft.com/visio/2010/relationships";

function relationship(type, target) {
  return `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
    <Relationship Id="rId1" Type="${visioRelationships}/${type}" Target="${target}"/>
  </Relationships>`;
}

function newVisioDrawing() {
  const parts = {
    "[Content_Types].xml": `<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
      <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
      <Default Extension="xml" ContentType="application/xml"/>
      <Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
      <Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
      <Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.page+xml"/>
    </Types>`,
    "_rels/.rels": relationship("document", "visio/document.xml"),
    "visio/document.xml": `<VisioDocument xmlns="${visio}"/>`,
    "visio/_rels/document.xml.rels": relationship("pages", "pages/pages.xml"),
    "visio/pages/pages.xml": `<Pages xmlns="${visio}" xmlns:r="${officeRelationships}">
      <Page ID="1" Name="Page-1" NameU="Page-1">
        <PageSheet>
          <Cell N="PageWidth" V="8.2677165354"/>
          <Cell N="PageHeight" V="11.6929133858"/>
          <Cell N="PageScale" V="1"/>
          <Cell N="DrawingScale" V="1"/>
        </PageSheet>
        <Rel r:id="rId1"/>
      </Page>
    </Pages>`,
    "visio/pages/_rels/pages.xml.rels": relationship("page", "page1.xml"),
    "visio/pages/page1.xml": `<PageContents xmlns="${visio}"><Shapes/></PageContents>`,
  };
  return zipSync(Object.fromEntries(Object.entries(parts).map(([name, xml]) => [name, strToU8(xml)])));
}

export function createDocument(extension) {
  if (extension === "vsdx") return newVisioDrawing();
  if (extension !== "drawio") throw new Error("Expected a Visio or draw.io drawing.");
  return strToU8(`<mxfile compressed="false">
    <diagram id="page-1" name="Page-1">
      <mxGraphModel grid="1" gridSize="10" guides="1" tooltips="1" connect="1" page="1" pageScale="1" pageWidth="827" pageHeight="1169">
        <root><mxCell id="0"/><mxCell id="1" parent="0"/></root>
      </mxGraphModel>
    </diagram>
  </mxfile>`);
}
