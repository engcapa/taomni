import * as React from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { wordFormatting } from "./wordFormatting.js";
import { wordStyleCatalog } from "./wordParagraphMarks.js";
import { editableParagraphs } from "./wordXml.js";

afterEach(() => {
  document.getSelection().removeAllRanges();
  vi.unstubAllGlobals();
});

it("keeps an incoming table selection during focus", async () => {
  vi.stubGlobal("__taomniHost", { React });
  const { WordParagraphEditor } = await import("./WordParagraphEditor.jsx");
  const xml = '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
    + "<w:body><w:tbl><w:tr><w:tc><w:p><w:r><w:t>Ready</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>";
  const docx = { xml, paragraphs: editableParagraphs(xml) };
  const model = wordFormatting(xml);
  const onSelect = vi.fn();
  render(<WordParagraphEditor docx={docx} model={model} styleCatalog={wordStyleCatalog(undefined, model, {})}
    paragraph={docx.paragraphs[0]} value="Ready" name="Table cell paragraph"
    onFocus={() => {}} onSelect={onSelect} />);
  const field = screen.getByRole("textbox");
  const selection = document.getSelection();
  act(() => field.focus());
  // jsdom resets a pre-existing selection in focus(). Send the browser's
  // focus event with its incoming selection already present in the document.
  selection.selectAllChildren(field);
  fireEvent.focusIn(field);

  expect(document.activeElement).toBe(field);
  expect(selection.toString()).toBe("Ready");
  expect(onSelect).toHaveBeenLastCalledWith({ start: 0, end: 5, direction: "forward" }, "Ready");
});
