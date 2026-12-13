import { expect, it } from "vitest";
import { markdownLink, markdownTarget, headingIndex } from "./markdownLinks";
import { referencesMarkdown } from "../components/viewer/markdown/MarkdownBacklinks";

it("resolves relative Markdown paths and encoded anchors within a root", () => {
  expect(markdownLink("A%20B.markdown#标题")).toEqual({ file: "A B.markdown", fragment: "标题" });
  expect(markdownLink("#hello")).toEqual({ file: "", fragment: "hello" });
  expect(markdownTarget("C:/repo/docs/file.md", "../A B.markdown")).toBe("C:/repo/A B.markdown");
  for (const href of ["https://example.com/a.md", "mailto:user@example.com", "image.png", "/abs.md"])
    expect(markdownLink(href)).toBeNull();
});

it("disambiguates duplicate headings including Unicode", () => {
  const titles = ["Intro", "我的 标题!", "我的 标题!"];
  expect(headingIndex(titles, "我的-标题-1")).toBe(2);
  expect(headingIndex(titles, "missing")).toBe(-1);
});

it("matches backlinks by resolved file and ignores images and code spans", () => {
  expect(referencesMarkdown("a/b.md", "[test](../c.md#ok)", "c.md")).toBe(true);
  expect(referencesMarkdown("a/b.md", "[test](c.md)", "c.md")).toBe(false);
  expect(referencesMarkdown("b.md", "![image](c.md) `[test](c.md)`", "c.md")).toBe(false);
});
