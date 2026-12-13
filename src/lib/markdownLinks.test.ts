import { describe, expect, it } from "vitest";
import {
  headingIndex,
  markdownLink,
  markdownTarget,
  parseMarkdownHref,
  relativeMarkdownHref,
  stripMarkdownExtension,
} from "./markdownLinks";
import { documentPathKey, joinRootPath, pathContainedInRoot } from "./openFile/pathIdentity";
import { referencesMarkdown } from "../components/viewer/markdown/MarkdownBacklinks";

describe("markdownLinks", () => {
  it("resolves relative Markdown paths and encoded anchors within a root", () => {
    expect(markdownLink("A%20B.markdown#标题")).toEqual({ file: "A B.markdown", fragment: "标题" });
    expect(markdownLink("note.mdown#%E4%B8%AD%E6%96%87")).toEqual({ file: "note.mdown", fragment: "中文" });
    expect(markdownLink("#hello")).toEqual({ file: "", fragment: "hello" });
    expect(markdownTarget("C:/repo/docs/file.md", "../A B.markdown")).toBe("C:/repo/A B.markdown");
    for (const href of ["https://example.com/a.md", "mailto:user@example.com", "image.png", "/abs.md"]) {
      expect(markdownLink(href)).toBeNull();
    }
  });

  it("classifies anchors, relative files (including TOML), allowed externals, and invalid inputs", () => {
    expect(parseMarkdownHref("#%E6%A0%87%E9%A2%98")).toEqual({ kind: "anchor", fragment: "标题" });
    expect(parseMarkdownHref("../Cargo.toml")).toEqual({
      kind: "relative",
      file: "../Cargo.toml",
      fragment: "",
      isMarkdown: false,
    });
    expect(parseMarkdownHref("guide.mdown#sec")).toEqual({
      kind: "relative",
      file: "guide.mdown",
      fragment: "sec",
      isMarkdown: true,
    });
    expect(parseMarkdownHref("https://example.com/docs")).toEqual({
      kind: "external",
      href: "https://example.com/docs",
    });
    expect(parseMarkdownHref("mailto:dev@example.com")).toEqual({
      kind: "external",
      href: "mailto:dev@example.com",
    });

    for (const bad of [
      "",
      "   ",
      "javascript:alert(1)",
      "file:///etc/passwd",
      "data:text/html,hi",
      "/abs/path.md",
      "\\abs\\path.md",
      "%2Fetc%2Fpasswd",
      "C%3A/secret.md",
      "foo%00bar.md",
      "bad%ZZ.md",
      "ok.md#bad%ZZ",
    ]) {
      expect(parseMarkdownHref(bad).kind, `expected invalid for ${bad}`).toBe("invalid");
    }
    expect(() => markdownLink("bad%ZZ.md")).toThrow(/percent-encoding/i);
  });

  it("pins drive roots, UNC shares, long-path prefixes, and workspace boundaries", () => {
    expect(markdownTarget("C:/Repo/docs/a.md", "../b.md", "c:/repo")).toBe("C:/Repo/b.md");
    expect(() => markdownTarget("C:/Repo/docs/a.md", "../../outside.md", "c:/repo")).toThrow(/outside workspace/i);
    expect(() => markdownTarget("C:/a.md", "../escape.md")).toThrow(/outside workspace/i);

    expect(markdownTarget("//server/share/docs/a.md", "../b.md", "//SERVER/SHARE")).toBe("//server/share/b.md");
    expect(() => markdownTarget("//server/share/docs/a.md", "../../other-share/b.md")).toThrow(/outside workspace/i);

    expect(markdownTarget("\\\\?\\C:\\Repo\\docs\\a.md", "../b.md", "C:\\repo")).toBe("//?/C:/Repo/b.md");
    expect(() => markdownTarget("\\\\?\\C:\\Repo\\docs\\a.md", "../../b.md", "C:\\repo")).toThrow(/outside workspace/i);

    expect(markdownTarget("\\\\?\\UNC\\srv\\shr\\docs\\a.md", "../b.md", "//srv/shr")).toBe("//?/UNC/srv/shr/b.md");
    expect(() => markdownTarget("\\\\?\\UNC\\srv\\shr\\docs\\a.md", "../../b.md")).toThrow(/outside workspace/i);

    // Similar directory prefix must never count as contained
    expect(pathContainedInRoot("/book2/a.md", "/book")).toBe(false);
    expect(pathContainedInRoot("/book/a.md", "/book")).toBe(true);
    expect(() => markdownTarget("/book/a.md", "../book2/b.md", "/book")).toThrow(/outside workspace/i);
  });

  it("computes relative hrefs cleanly across Windows drive casing and rejects cross-root paths", () => {
    expect(relativeMarkdownHref("C:/Repo/docs/a.md", "c:/repo/sub/My Note.md")).toBe("../sub/My%20Note.md");
    expect(relativeMarkdownHref("/repo/docs/a.md", "/repo/b.md")).toBe("../b.md");
    expect(() => relativeMarkdownHref("C:/repo/a.md", "D:/repo/b.md")).toThrow(/outside workspace/i);
    expect(joinRootPath("/repo/", "docs/a.md")).toBe("/repo/docs/a.md");
    expect(documentPathKey("//?/UNC/Srv/Share/Doc.md")).toBe("//srv/share/doc.md");
    expect(stripMarkdownExtension("guide.mdown")).toBe("guide");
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
});
