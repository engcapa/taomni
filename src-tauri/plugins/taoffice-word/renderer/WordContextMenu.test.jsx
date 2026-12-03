import * as React from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { editWordStructure, openDocx, wordDocumentForStructure, WORD_BODY_STRUCTURE } from "./docxPackage.js";
import { wordFormatting } from "./wordFormatting.js";
import { wordPageLayout } from "./wordPageLayout.js";
import { wordStyleCatalog } from "./wordParagraphMarks.js";
import { setWordParagraphSelection } from "./wordParagraphSelection.js";
import { zipOfficeParts } from "../../../crates/taomni-plugin-api/frontend/officeArchive.js";

let WordEditingPage;
let useWordFormattingRibbon;
let useWordReview;
let sanitizePictureFilename;

function renderMenuItems(items, onClose) {
  return items.filter((item) => !item.separator).map((item) => <React.Fragment key={item.testId}>
    <button type="button"
      role={item.role ?? (item.checked !== undefined ? "menuitemcheckbox" : "menuitem")}
      aria-checked={item.checked} disabled={item.disabled} data-testid={item.testId}
      onClick={() => { if (item.onClick) { item.onClick(); onClose("action"); } }}>
      {item.label}
    </button>
    {item.children && renderMenuItems(item.children, onClose)}
  </React.Fragment>);
}

function stubHost() {
  vi.stubGlobal("__taomniHost", {
    React,
    ui: {
      AnchoredMenu: ({ items, testId, ariaLabel, onClose }) => <div role="menu" aria-label={ariaLabel}
        data-testid={testId} tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape") onClose("escape"); }}>
        {renderMenuItems(items, onClose)}
      </div>,
    },
  });
}

beforeAll(async () => {
  stubHost();
  ({ WordEditingPage } = await import("./WordEditingPage.jsx"));
  ({ useWordFormattingRibbon } = await import("./WordFormatRibbon.jsx"));
  ({ useWordReview } = await import("./WordReview.jsx"));
  ({ sanitizePictureFilename } = await import("./WordContextMenu.jsx"));
  vi.unstubAllGlobals();
});

beforeEach(stubHost);
afterEach(() => {
  cleanup();
  document.getSelection().removeAllRanges();
  vi.unstubAllGlobals();
});

const PNG_1X1 = Uint8Array.from([
  137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
  0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0,
  0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 0, 0, 3, 1,
  1, 0, 24, 221, 141, 176, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
]);

function makeDocx(bodyXml, extraParts = {}) {
  const encoder = new TextEncoder();
  const docXml = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    + '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
    + ' xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"'
    + ' xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"'
    + ' xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"'
    + ' xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">'
    + `<w:body>${bodyXml}<w:sectPr/></w:body></w:document>`;
  const typesXml = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    + '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
    + '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
    + '<Default Extension="xml" ContentType="application/xml"/>'
    + '<Default Extension="png" ContentType="image/png"/>'
    + '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
    + "</Types>";
  const parts = {
    "[Content_Types].xml": encoder.encode(typesXml),
    "word/document.xml": encoder.encode(docXml),
    ...extraParts,
  };
  return openDocx(zipOfficeParts(parts));
}

function Harness({ initialDocx }) {
  const [edits, setEdits] = React.useState(() => new Map());
  const workspace = React.useRef(null);
  const editor = React.useRef(null);
  const label = (_, en) => en;
  const draft = React.useMemo(() => ({
    edits,
    saving: false,
    edit(key, value, original) {
      setEdits((prev) => {
        const next = new Map(prev);
        if (value === original) next.delete(key);
        else next.set(key, value);
        return next;
      });
    },
    replaceEdits(next) {
      setEdits(new Map(next));
      return true;
    },
  }), [edits]);
  const document = React.useMemo(
    () => wordDocumentForStructure(initialDocx, edits.get(WORD_BODY_STRUCTURE), undefined),
    [initialDocx, edits],
  );
  const model = React.useMemo(() => wordFormatting(document.xml), [document]);
  const engine = React.useMemo(() => ({ kind: "compatibility", prepare: () => {} }), []);
  const format = useWordFormattingRibbon({ document, model, draft, engine, editing: true, platform: "linux", label });
  const review = useWordReview({ document, draft, editing: true, active: true, workspace, label });
  const layout = React.useMemo(() => wordPageLayout(document, model), [document, model]);
  const styleCatalog = React.useMemo(() => wordStyleCatalog(document.parts["word/styles.xml"], model, document.parts), [document, model]);

  return <div ref={workspace}>
    <WordEditingPage document={document} model={model} layout={layout} draft={draft} editor={editor}
      label={label} zoom={1} active format={format} review={review} styleCatalog={styleCatalog}
      formatEngine="compatibility" platform="linux" selectParagraph={() => {}}
      onSelectRange={(range) => { format.select(range); review.select(range); }}
      onStructure={(operation) => {
        const result = editWordStructure(document, draft.edits, operation);
        return result && draft.replaceEdits(result.edits) ? result.focus : null;
      }} />
    {review.dialog}
  </div>;
}

it("sanitizes picture filenames and appends svg for rendered metafiles", () => {
  expect(sanitizePictureFilename({ path: "word/media/image1.wmf", src: "data:image/svg+xml;charset=utf-8,abc" })).toBe("image1.wmf.svg");
  expect(sanitizePictureFilename({ alt: "chart:1/2", src: "data:image/png;base64,AA==" })).toBe("chart_1_2");
  expect(sanitizePictureFilename({ src: "data:image/png;base64,AA==" })).toBe("picture.png");
});

it("supports body copy, cut, paste, formatting, alignment, track change, and Escape focus return", async () => {
  const writeText = vi.fn(() => Promise.reject(new Error("blocked")));
  const readText = vi.fn(() => Promise.reject(new Error("blocked")));
  vi.stubGlobal("navigator", { clipboard: { writeText, readText } });

  const docx = makeDocx("<w:p><w:r><w:t>Hello world</w:t></w:r></w:p><w:p><w:r><w:t>Target</w:t></w:r></w:p>");
  render(<Harness initialDocx={docx} />);
  const paragraphs = screen.getAllByTestId("taoffice-word-paragraph");
  const first = paragraphs[0];
  const second = paragraphs[1];

  // Collapsed selection disables Copy/Cut/Bold/Comment, enables Select paragraph & Alignment.
  act(() => {
    first.focus();
    setWordParagraphSelection(first, 0, 0);
  });
  fireEvent.keyDown(first, { key: "F10", shiftKey: true });
  expect(screen.getByTestId("taoffice-word-context-menu")).toBeVisible();
  expect(screen.getByTestId("taoffice-word-context-copy")).toBeDisabled();
  expect(screen.getByTestId("taoffice-word-context-cut")).toBeDisabled();
  expect(screen.getByTestId("taoffice-word-context-bold")).toBeDisabled();
  expect(screen.getByTestId("taoffice-word-context-comment")).toBeDisabled();
  expect(screen.getByTestId("taoffice-word-context-track-change")).not.toBeDisabled();

  // Escape closes the menu and returns focus to the paragraph.
  fireEvent.keyDown(screen.getByTestId("taoffice-word-context-menu"), { key: "Escape" });
  expect(screen.queryByTestId("taoffice-word-context-menu")).toBeNull();
  expect(document.activeElement).toBe(first);

  // Select "Hello" and toggle Bold + Center, then Cut and Paste into paragraph 2 via fallback clipboard.
  act(() => {
    first.focus();
    setWordParagraphSelection(first, 0, 5);
  });
  fireEvent.contextMenu(first, { clientX: 80, clientY: 60 });
  expect(screen.getByTestId("taoffice-word-context-bold")).toHaveAttribute("aria-checked", "false");
  fireEvent.click(screen.getByTestId("taoffice-word-context-bold"));
  expect(first.querySelector("span[data-word-bold]")).toHaveTextContent("Hello");

  fireEvent.contextMenu(first, { clientX: 80, clientY: 60 });
  expect(screen.getByTestId("taoffice-word-context-bold")).toHaveAttribute("aria-checked", "true");
  fireEvent.click(screen.getByTestId("taoffice-word-context-align-center"));
  expect(first.parentElement.style.textAlign).toBe("center");

  act(() => {
    first.focus();
    setWordParagraphSelection(first, 0, 6);
  });
  fireEvent.contextMenu(first, { clientX: 80, clientY: 60 });
  fireEvent.click(screen.getByTestId("taoffice-word-context-cut"));
  expect(first.textContent).toBe("world");

  act(() => {
    second.focus();
    setWordParagraphSelection(second, 6, 6);
  });
  fireEvent.contextMenu(second, { clientX: 80, clientY: 100 });
  fireEvent.click(screen.getByTestId("taoffice-word-context-paste"));
  await waitFor(() => expect(second.textContent).toBe("TargetHello "));
});

it("supports table cell selection, comment trigger, and picture caption insertion without moving drawings", () => {
  const rels = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    + '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
    + '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/photo.png"/>'
    + "</Relationships>";
  const drawing = "<w:drawing><wp:inline><wp:extent cx=\"952500\" cy=\"952500\"/>"
    + '<wp:docPr id="1" name="SamplePhoto"/>'
    + "<a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed=\"rId1\"/></pic:blipFill></pic:pic></a:graphicData></a:graphic>"
    + "</wp:inline></w:drawing>";
  const docx = makeDocx(
    `<w:tbl><w:tr><w:tc><w:p><w:r><w:t>450</w:t></w:r></w:p></w:tc></w:tr></w:tbl>`
    + `<w:p><w:r>${drawing}</w:r></w:p>`,
    {
      "word/_rels/document.xml.rels": new TextEncoder().encode(rels),
      "word/media/photo.png": PNG_1X1,
    },
  );
  render(<Harness initialDocx={docx} />);
  const cellParagraph = screen.getAllByTestId("taoffice-word-paragraph")[0];
  expect(cellParagraph.dataset.location).toBe("table");

  // Right-click table cell -> Select cell -> right-click again -> Insert comment opens dialog with "450".
  fireEvent.contextMenu(cellParagraph, { clientX: 40, clientY: 40 });
  expect(screen.getByTestId("taoffice-word-context-select-all")).toHaveTextContent("Select cell");
  expect(screen.queryByTestId("taoffice-word-context-track-change")).toBeNull();
  fireEvent.click(screen.getByTestId("taoffice-word-context-select-all"));
  expect(document.getSelection().toString()).toBe("450");

  fireEvent.contextMenu(cellParagraph, { clientX: 40, clientY: 40 });
  expect(screen.getByTestId("taoffice-word-context-comment")).not.toBeDisabled();
  fireEvent.click(screen.getByTestId("taoffice-word-context-comment"));
  expect(screen.getByTestId("taoffice-word-comment-dialog")).toBeVisible();
  expect(screen.getByTestId("taoffice-word-comment-range")).toHaveTextContent("450");
  fireEvent.click(screen.getByTestId("taoffice-word-comment-cancel"));

  // Right-click inline picture -> Insert caption splits after drawing, keeping image in original paragraph.
  const img = document.querySelector("img.taoffice-word-picture");
  expect(img).not.toBeNull();
  fireEvent.contextMenu(img, { clientX: 90, clientY: 140 });
  expect(screen.getByTestId("taoffice-word-context-caption")).not.toBeDisabled();
  expect(screen.getByTestId("taoffice-word-context-save-picture")).not.toBeDisabled();
  fireEvent.click(screen.getByTestId("taoffice-word-context-caption"));

  const updated = screen.getAllByTestId("taoffice-word-paragraph");
  expect(updated).toHaveLength(3);
  expect(updated[1].querySelectorAll("img.taoffice-word-picture")).toHaveLength(1);
  expect(updated[2].querySelectorAll("img.taoffice-word-picture")).toHaveLength(0);
  expect(document.activeElement).toBe(updated[2]);
});

it("exposes indent commands on bullet items and restricts edits on revision paragraphs", () => {
  const numbering = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
    + '<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
    + '<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/>'
    + '<w:lvlText w:val="•"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum>'
    + '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>';
  const docx = makeDocx(
    '<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>Bullet item</w:t></w:r></w:p>'
    + '<w:p><w:ins w:id="1" w:author="Reviewer"><w:r><w:t>Tracked text</w:t></w:r></w:ins></w:p>',
    { "word/numbering.xml": new TextEncoder().encode(numbering) },
  );
  render(<Harness initialDocx={docx} />);
  const paragraphs = screen.getAllByTestId("taoffice-word-paragraph");
  const bullet = paragraphs[0];
  const revised = paragraphs[1];

  fireEvent.contextMenu(bullet, { clientX: 50, clientY: 50 });
  expect(screen.getByTestId("taoffice-word-context-indent-increase")).not.toBeDisabled();
  expect(screen.getByTestId("taoffice-word-context-indent-decrease")).not.toBeDisabled();
  fireEvent.click(screen.getByTestId("taoffice-word-context-indent-increase"));
  expect(bullet.closest(".taoffice-word-bullet").style.marginInlineStart).toBe("0.75in");

  fireEvent.contextMenu(bullet, { clientX: 50, clientY: 50 });
  fireEvent.click(screen.getByTestId("taoffice-word-context-indent-decrease"));
  expect(bullet.closest(".taoffice-word-bullet").style.marginInlineStart).toBe("0.5in");

  // Revision paragraph is read-only textarea: Select paragraph works, mutating items stay disabled.
  act(() => {
    revised.focus();
    revised.setSelectionRange(0, 7);
  });
  fireEvent.contextMenu(revised, { clientX: 50, clientY: 110 });
  expect(screen.getByTestId("taoffice-word-context-copy")).not.toBeDisabled();
  expect(screen.getByTestId("taoffice-word-context-select-all")).not.toBeDisabled();
  for (const id of [
    "taoffice-word-context-cut",
    "taoffice-word-context-paste",
    "taoffice-word-context-bold",
    "taoffice-word-context-align",
    "taoffice-word-context-comment",
    "taoffice-word-context-track-change",
  ]) {
    expect(screen.getByTestId(id)).toBeDisabled();
  }
});
