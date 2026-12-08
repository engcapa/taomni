// @vitest-environment jsdom
import { strToU8, zipSync } from "fflate";
import { expect, it } from "vitest";
import { documentFonts, scriptFallbackFamilies } from "./documentFonts.js";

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

it("only loads theme script fonts for scripts actually present in the document", () => {
  const bytes = zipSync({
    "word/document.xml": strToU8(`<w:document xmlns:w="urn:word"><w:r><w:t>中文测试</w:t></w:r></w:document>`),
    "word/theme/theme1.xml": strToU8(`<a:theme xmlns:a="urn:draw"><a:fontScheme>
      <a:majorFont>
        <a:font script="Hant" typeface="新細明體"/>
        <a:font script="Hans" typeface="宋体"/>
      </a:majorFont>
      <a:minorFont>
        <a:latin typeface="Calibri"/>
        <a:font script="Hans" typeface="宋体"/>
        <a:font script="Hant" typeface="PMingLiU"/>
        <a:font script="Jpan" typeface="MS Gothic"/>
        <a:font script="Hang" typeface="Malgun Gothic"/>
      </a:minorFont>
    </a:fontScheme></a:theme>`),
  });

  const plan = documentFonts(bytes, "docx");
  expect(plan.families).toEqual(["Calibri", "宋体"]);
  expect(plan.families).not.toContain("新細明體");
  expect(plan.families).not.toContain("PMingLiU");
  expect(plan.families).not.toContain("MS Gothic");
  expect(plan.families).not.toContain("Malgun Gothic");
  expect(plan.fallbacks).toHaveLength(1);
});

it("extracts workbook fonts, emphasis, and gated theme scripts from XLSX packages", () => {
  const bytes = zipSync({
    "xl/styles.xml": strToU8(`<styleSheet xmlns="urn:xl"><fonts>
      <font><name val="Calibri"/></font>
      <font><b/><name val="微软雅黑"/></font>
      <font><b val="0"/><i/><name val="新宋体"/></font>
    </fonts></styleSheet>`),
    "xl/sharedStrings.xml": strToU8(`<sst xmlns="urn:xl">
      <si><t>季度预算</t></si>
      <si><r><rPr><rFont val="Noto Sans CJK SC"/></rPr><t>汇总</t></r></si>
    </sst>`),
    "xl/theme/theme1.xml": strToU8(`<a:theme xmlns:a="urn:draw"><a:fontScheme>
      <a:majorFont>
        <a:latin typeface="Cambria"/>
        <a:font script="Hans" typeface="宋体"/>
        <a:font script="Hang" typeface="Malgun Gothic"/>
      </a:majorFont>
    </a:fontScheme></a:theme>`),
  });

  const plan = documentFonts(bytes, "xlsx");
  expect(plan.families).toEqual(["Calibri", "微软雅黑", "新宋体", "Noto Sans CJK SC", "Cambria", "宋体"]);
  expect(plan.styles).toEqual(["bold", "italic", "boldItalic"]);
  expect(plan.fallbacks).toHaveLength(1);
  expect(plan.fallbacks[0]).toContain("Microsoft YaHei");
});

it("extracts non-Base14 fonts, bold styles, and CJK orderings from PDF bytes", () => {
  const sample = `%PDF-1.7
1 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >> endobj
2 0 obj << /Type /Font /Subtype /Type0 /BaseFont /ABCDEF+Microsoft#20YaHei-Bold /Encoding /UniGB-UTF16-H >> endobj
3 0 obj << /Type /Font /Subtype /CIDFontType2 /BaseFont /SimSun /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 2 >> >> endobj
`;
  const plan = documentFonts(strToU8(sample), "pdf");
  expect(plan.families).toEqual(["Microsoft YaHei", "SimSun"]);
  expect(plan.styles).toEqual(["bold"]);
  expect(plan.fallbacks).toHaveLength(1);
  expect(plan.fallbacks[0]).toContain("SimSun");
});

it("exposes allowlisted CJK fallback chains by script name", () => {
  expect(scriptFallbackFamilies("chinese")).toContain("Noto Sans CJK SC");
  expect(scriptFallbackFamilies("japanese")).toContain("Noto Sans CJK JP");
  expect(scriptFallbackFamilies("korean")).toContain("Noto Sans CJK KR");
  expect(scriptFallbackFamilies("unknown")).toEqual([]);
});
