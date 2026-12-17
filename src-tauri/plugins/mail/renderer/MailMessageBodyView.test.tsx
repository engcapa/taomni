import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MailMessageBodyView } from "./MailMessageBodyView";

describe("MailMessageBodyView", () => {
  afterEach(() => {
    cleanup();
    Reflect.deleteProperty(globalThis, "__taomniMailRendererHost");
  });

  it("defaults to HTML and can switch to plain when both parts exist", () => {
    render(
      <MailMessageBodyView
        html="<p>HTML body</p>"
        text={"> quoted plain\nhttps://example.com"}
        allowRemoteImages={false}
        preferDark={false}
        fontSize={14}
        title="Mixed"
      />,
    );

    expect(screen.getByTestId("mail-body-mode-toggle")).toBeInTheDocument();
    const frame = screen.getByTestId("mail-reader-html");
    expect(frame.getAttribute("srcdoc") ?? "").toContain("HTML body");

    fireEvent.click(screen.getByTestId("mail-body-mode-plain"));
    expect(screen.getByTestId("mail-reader-text")).toBeInTheDocument();
    expect(screen.getByText("quoted plain")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "https://example.com" })).toHaveAttribute(
      "href",
      "https://example.com",
    );
  });

  it("renders plain-only with dark paper when preferDark", () => {
    const plain = ["> one", ">> two"].join("\n");
    render(
      <MailMessageBodyView
        text={plain}
        allowRemoteImages={false}
        preferDark
        fontSize={15}
      />,
    );

    expect(screen.queryByTestId("mail-body-mode-toggle")).not.toBeInTheDocument();
    const paper = screen.getByTestId("mail-reader-paper");
    expect(paper).toHaveAttribute("data-reader-theme", "dark");
    expect(paper.className).toContain("is-dark");
    expect(screen.getByText("one")).toBeInTheDocument();
    expect(screen.getByText("two")).toBeInTheDocument();
  });

  it("supports body zoom and plain-text find highlighting", () => {
    render(
      <MailMessageBodyView
        text="Alpha beta gamma beta"
        allowRemoteImages={false}
        fontSize={14}
      />,
    );

    fireEvent.click(screen.getByTestId("mail-body-zoom-in"));
    expect(screen.getByTestId("mail-body-zoom-reset")).toHaveTextContent("110%");

    fireEvent.click(screen.getByTestId("mail-body-find-toggle"));
    const input = screen.getByTestId("mail-body-find-input");
    fireEvent.change(input, { target: { value: "beta" } });
    expect(document.querySelectorAll(".taomni-mail-find-hit").length).toBeGreaterThanOrEqual(2);
  });

  it("opens plain-text links through the restricted host callback only on an explicit click", async () => {
    const open = vi.fn(async () => ({ ok: true, target: "internal" as const }));
    Object.defineProperty(globalThis, "__taomniMailRendererHost", {
      value: {
        webLinks: {
          openMailWebLink: open,
          getMailWebLinkDefaultTarget: () => "internal",
          isMailWebLinkHostAvailable: () => true,
        },
      },
      configurable: true,
    });
    render(
      <MailMessageBodyView
        text="Read https://example.test/docs?q=1 for details."
        allowRemoteImages={false}
        fontSize={14}
      />,
    );
    const link = screen.getByRole("link", { name: "https://example.test/docs?q=1" });
    // Body render and remote-image policy never open links.
    expect(open).not.toHaveBeenCalled();
    fireEvent.click(link);
    await waitFor(() => expect(open).toHaveBeenCalledWith(
      "https://example.test/docs?q=1",
      "mail",
      "default",
      undefined,
    ));
    expect(open).toHaveBeenCalledTimes(1);
  });

  it("intercepts HTTP(S) link clicks inside the HTML reader without opening on load", async () => {
    const open = vi.fn(async () => ({ ok: true, target: "internal" as const }));
    Object.defineProperty(globalThis, "__taomniMailRendererHost", {
      value: {
        webLinks: {
          openMailWebLink: open,
          getMailWebLinkDefaultTarget: () => "internal",
          isMailWebLinkHostAvailable: () => true,
        },
      },
      configurable: true,
    });
    render(
      <MailMessageBodyView
        html={'<p><a href="https://example.test/html-link">site</a></p>'}
        allowRemoteImages={false}
        fontSize={14}
      />,
    );
    const frame = await screen.findByTestId("mail-reader-html") as HTMLIFrameElement;
    fireEvent.load(frame);
    expect(open).not.toHaveBeenCalled();
    const doc = frame.contentDocument!;
    const anchor = doc.createElement("a");
    anchor.setAttribute("href", "https://example.test/html-link");
    doc.body.append(anchor);
    anchor.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    await waitFor(() => expect(open).toHaveBeenCalledWith(
      "https://example.test/html-link",
      "mail",
      "default",
      undefined,
    ));
  });

  it("reports a host failure without silently opening a fallback window", async () => {
    const open = vi.fn(async () => ({
      ok: false,
      error: "Could not open the link in the built-in browser.",
      code: "internal-failed",
      retryable: true,
    }));
    Object.defineProperty(globalThis, "__taomniMailRendererHost", {
      value: {
        webLinks: {
          openMailWebLink: open,
          getMailWebLinkDefaultTarget: () => "internal",
          isMailWebLinkHostAvailable: () => true,
        },
      },
      configurable: true,
    });
    const onWebLinkError = vi.fn();
    render(
      <MailMessageBodyView
        text="https://example.test/error"
        allowRemoteImages={false}
        fontSize={14}
        onWebLinkError={onWebLinkError}
      />,
    );
    fireEvent.click(screen.getByRole("link", { name: "https://example.test/error" }));
    await waitFor(() => expect(onWebLinkError).toHaveBeenCalledWith("Could not open the link in the built-in browser."));
  });
});
