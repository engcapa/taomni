import { expect, it } from "vitest";
import { wordFormatting } from "./wordFormatting.js";
import { wordBodyPictures } from "./wordPictures.js";

it("chooses one renderable alternate branch and respects standalone VML picture dimensions", () => {
  const rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
  const vml = '<w:pict><v:shape style="width:72pt;height:0.5in"><v:imagedata r:id="vml"/></v:shape></w:pict>';
  const xml = '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
    + 'xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:v="urn:schemas-microsoft-com:vml" '
    + 'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="' + rel + '"><w:body><w:p><w:r>'
    + '<mc:AlternateContent><mc:Choice Requires="a"><w:drawing><a:blip r:embed="modern"/></w:drawing></mc:Choice>'
    + '<mc:Fallback>' + vml + '</mc:Fallback></mc:AlternateContent>' + vml + '</w:r></w:p></w:body></w:document>';
  const parts = { "word/media/one.png": new Uint8Array([1]), "word/media/two.png": new Uint8Array([2]),
    "word/_rels/document.xml.rels": new TextEncoder().encode('<Relationships>'
      + '<Relationship Id="vml" Type="' + rel + '/image" Target="media/two.png"/>'
      + '<Relationship Id="modern" Type="' + rel + '/image" Target="media/one.png"/></Relationships>') };
  const pictures = wordBodyPictures(wordFormatting(xml), parts).get(0);
  expect(pictures.map(picture => picture.path)).toEqual(["word/media/one.png", "word/media/two.png"]);
  expect(pictures[1]).toMatchObject({ width: 96, height: 48 });
});
