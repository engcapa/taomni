import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { hideUnavailableBrowserCalls } from "./browserToolMarkers";
import { MessageBubble } from "./MessageBubble";
import { setLocale } from "../../lib/i18n";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke, convertFileSrc: (path: string) => path }));

const marker = "[TOOL_CALL]";
const blocked = marker + JSON.stringify({
  tool: "taomni_control__browser.fill",
  args: { data: { text: 'private } " field {', url: "https://private.invalid/" } },
  description: "private title", preview: "private preview", requires_confirmation: false,
});
const ordinary = marker + JSON.stringify({ tool: "session_open", args: { session_id: "saved" } });

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("Agent browser requests in previous conversations", () => {
  it("removes only browser metadata from a complete marker and preserves other text and adjacent markers", () => {
    expect(hideUnavailableBrowserCalls("start" + blocked + ordinary + blocked + "end")).toBe(
      "start" + marker + '{"tool":"browser"}' + ordinary + marker + '{"tool":"browser"}end',
    );
    for (const unchanged of [ordinary, marker + "{broken", "browser_read", "draft " + marker + "{text}"]) {
      expect(hideUnavailableBrowserCalls(unchanged)).toBe(unchanged);
    }
  });

  it("shows a refusal instead of a permission card and leaves user-authored text literal", () => {
    setLocale("en");
    const message = { id: "msg", thread_id: "thread", created_at: 1, redacted: false, content: "Earlier " + blocked };
    const { rerender } = render(<MessageBubble message={{ ...message, role: "assistant" }} />);
    expect(screen.getByText("Earlier")).toBeVisible();
    expect(screen.getByTestId("agent-browser-unavailable")).toHaveTextContent("No browser action ran");
    expect(screen.queryByTestId("ai-chat-cc-permission-allow")).toBeNull();
    expect(document.body).not.toHaveTextContent(/private|taomni_control|browser.fill/);
    rerender(<MessageBubble message={{ ...message, role: "user" }} />);
    expect(screen.queryByTestId("agent-browser-unavailable")).toBeNull();
    expect(document.body).toHaveTextContent("private preview");
    expect(invoke).not.toHaveBeenCalledWith("agent_execute_tool", expect.anything());
  });
});
