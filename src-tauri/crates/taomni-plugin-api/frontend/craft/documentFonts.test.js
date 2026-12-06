// @vitest-environment jsdom
import { strToU8, zipSync } from "fflate";
import { expect, it } from "vitest";
import { documentFonts } from "./documentFonts.js";

it("includes style variants inherited from separate DOCX run properties", () => {
  const bytes = zipSync({
    "word/document.xml": strToU8(`<w:document xmlns:w="urn:word"><w:r><w:rPr>
      <w:rFonts w:eastAsia="Noto Sans CJK SC"/><w:i/>
    </w:rPr><w:t>汉字</w:t></w:r></w:document>`),
    "word/styles.xml": strToU8(`<w:styles xmlns:w="urn:word"><w:style><w:rPr><w:bCs/>
      </w:rPr></w:style></w:styles>`),
  });

  const plan = documentFonts(bytes, "docx");
  expect(plan.families).toEqual(["Noto Sans CJK SC"]);
  expect(plan.styles).toEqual(["bold", "italic", "boldItalic"]);
  expect(plan.fallbacks[0]).toContain("Noto Sans CJK SC");
});

it("honors PowerPoint emphasis attributes and disabled Word emphasis", () => {
  const slide = zipSync({ "ppt/slides/slide1.xml": strToU8(`<a:p xmlns:a="urn:slide">
    <a:pPr><a:defRPr b="1" i="0"><a:latin typeface="Arial"/></a:defRPr></a:pPr>
  </a:p>`) });
  const document = zipSync({ "word/document.xml": strToU8(`<w:rPr xmlns:w="urn:word">
    <w:b w:val="false"/><w:i w:val="0"/>
  </w:rPr>`) });

  expect(documentFonts(slide, "pptx")).toEqual({ families: ["Arial"], fallbacks: [], styles: ["bold"] });
  expect(documentFonts(document, "docx").styles).toEqual([]);
});
