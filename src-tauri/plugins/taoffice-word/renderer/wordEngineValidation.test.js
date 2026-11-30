import { describe, expect, it } from "vitest";
import { mergeWordEngineParagraph, wordEngineOperation } from "./wordEngineValidation.js";
import { patchWordParagraphMarks } from "./wordParagraphMarks.js";

const ns = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const wrap = (body) => `<w:document xmlns:w="${ns}"><w:body>${body}</w:body></w:document>`;
const main = '<w:p><w:r><w:rPr><w:i/></w:rPr><w:t>Terms and conditions</w:t></w:r></w:p>';
const other = '<w:p> <w:r><w:t>Unmodified</w:t></w:r> </w:p>';
const operation = { index: 0, start: 0, end: 5, mark: "bold", enabled: true };

describe("Word engine paragraph preservation", () => {
  it("includes the source story and accepts only the requested run change", () => {
    const source = wrap(main + other);
    const edit = wordEngineOperation(source, operation);
    expect(edit).toMatchObject({ position: 0, paragraphs: ["Terms and conditions", "Unmodified"] });
    const expected = patchWordParagraphMarks(source, operation);
    const output = expected.replace('<w:b w:val="1"/><w:bCs w:val="1"/>', "<w:b/>")
      .replace("Unmodified", "Rewritten by engine");
    const result = mergeWordEngineParagraph(source, expected, output, edit);
    expect(result).toContain(other);
    expect(result).toContain("<w:b/><w:i/>");
    expect(result).not.toContain("Rewritten by engine");
    expect(mergeWordEngineParagraph(source, expected, output.replace("<w:i/>", ""), edit)).toBeNull();
  });

  it("retains the compatibility path when the selected text uses distinct complex-script formatting", () => {
    const source = wrap(main.replace("<w:i/>", "<w:i/><w:bCs/>"));
    expect(wordEngineOperation(source, operation)).toBeNull();
    expect(patchWordParagraphMarks(source, operation)).toContain('w:bCs w:val="1"');
  });
});
