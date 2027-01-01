import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { HtmlThumbnail } from "./HtmlThumbnail";

afterEach(cleanup);

function srcdoc(): string {
  const frame = screen.getByTestId("explorer-preview-html") as HTMLIFrameElement;
  return frame.getAttribute("srcdoc") ?? "";
}

describe("Explorer passive HtmlThumbnail", () => {
  it("renders a passive sandbox: empty sandbox, no-referrer and strict CSP without network", () => {
    render(<HtmlThumbnail content="<h1>Report</h1><p>Body</p>" title="report.html" />);
    const frame = screen.getByTestId("explorer-preview-html") as HTMLIFrameElement;
    expect(frame).toHaveAttribute("sandbox", "");
    expect(frame).toHaveAttribute("referrerpolicy", "no-referrer");
    expect(frame).toHaveAttribute("title", "report.html");
    expect(frame).not.toHaveAttribute("src");
    expect(frame.getAttribute("sandbox")).not.toContain("allow-scripts");
    const doc = srcdoc();
    expect(doc).toContain("default-src 'none'");
    expect(doc).toContain("style-src 'unsafe-inline'");
    expect(doc).toContain("img-src data:");
    expect(doc).toContain("form-action 'none'");
    expect(doc).toContain("base-uri 'none'");
    expect(doc).not.toMatch(/script-src|connect-src|https?:/);
    expect(doc).toContain("<h1>Report</h1>");
  });

  it("removes scripts, active references, forms and event handlers; CSP blocks residual inline-style fetches", () => {
    const hostile = `<!doctype html><html><head><base href="https://evil.invalid/"><link rel="stylesheet" href="https://evil.invalid/a.css"></head>
      <body onload="alert(1)"><script>window.parent.pwned=true</script>
      <iframe src="https://evil.invalid/frame"></iframe><object data="x"></object><embed src="y">
      <form action="https://evil.invalid/post"><input name="q"></form>
      <img src="https://evil.invalid/track.png" srcset="https://evil.invalid/2x.png 2x" onerror="alert(2)">
      <a href="https://evil.invalid/link" ping="https://evil.invalid/ping">link</a>
      <div style="background:url(https://evil.invalid/bg.png)">text</div>
      <p data-secret="x">safe</p></body></html>`;
    render(<HtmlThumbnail content={hostile} title="hostile.html" />);
    const frame = screen.getByTestId("explorer-preview-html") as HTMLIFrameElement;
    const doc = srcdoc();
    expect(frame).toHaveAttribute("sandbox", "");
    for (const forbidden of ["<script", "<iframe", "<object", "<embed", "<base", "<form", "<link"]) {
      expect(doc.toLowerCase()).not.toContain(forbidden);
    }
    for (const attribute of [" onload", " onerror", " src=", " href=", " srcset=", " ping=", " action=", " data-secret"]) {
      expect(doc.toLowerCase()).not.toContain(attribute);
    }
    // Remote URLs may survive only inside inert inline style text; the strict
    // CSP (`img-src data:`, `default-src 'none'`) still refuses any fetch.
    expect(doc).not.toContain("<img src");
    expect(doc).toContain("img-src data:");
    expect(doc).toContain("safe");
    expect(doc).toContain("text");
  });

  it("keeps inline presentation and text content without granting origin access", () => {
    render(<HtmlThumbnail content={'<style>p{color:red}</style><p style="font-weight:bold">Hi</p><img src="data:image/png;base64,iVBORw0KGgo=" alt="pixel">'} title="inline.html" />);
    const doc = srcdoc();
    expect(doc).toContain("color:red");
    expect(doc).toContain("font-weight:bold");
    expect(doc).toContain("Hi");
    expect(doc).not.toContain("data:image/png");
  });
});
