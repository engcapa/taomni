import { strToU8 } from "fflate";
import { writeVsdx } from "./vsdxWriter.js";

export function createDocument(extension) {
  if (extension === "vsdx") return writeVsdx([{ name: "Page-1", width: 210 / 25.4, height: 297 / 25.4, shapes: "" }]);
  if (extension !== "drawio") throw new Error("Expected a Visio or draw.io drawing.");
  return strToU8(`<mxfile compressed="false">
    <diagram id="page-1" name="Page-1">
      <mxGraphModel grid="1" gridSize="10" guides="1" tooltips="1" connect="1" page="1" pageScale="1" pageWidth="827" pageHeight="1169">
        <root><mxCell id="0"/><mxCell id="1" parent="0"/></root>
      </mxGraphModel>
    </diagram>
  </mxfile>`);
}
