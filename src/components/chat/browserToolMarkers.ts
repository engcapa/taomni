import { isAgentBrowserTool } from "../../lib/agentBrowserGuard";

const marker = "[TOOL_CALL]";

// The legacy chat parser only understands flat objects. Never turn nested
// JSON from a page or model into a new executable tool by expanding its
// grammar. Collapse only unavailable browser calls to a safe flat notice.
export function hideUnavailableBrowserCalls(text: string): string {
  let next = text.indexOf(marker + "{");
  if (next === -1) return text;
  let rest = 0;
  const parts: string[] = [];
  while (next !== -1) {
    const start = next + marker.length;
    let depth = 0;
    let quoted = false;
    let end = start;
    for (; end < text.length; end++) {
      const char = text[end];
      if (quoted && char === "\\") {
        end++;
      } else if (char === '"') {
        quoted = !quoted;
      } else if (!quoted && char === "{") {
        depth++;
      } else if (!quoted && char === "}" && --depth === 0) {
        end++;
        break;
      }
    }
    if (depth !== 0) break;
    try {
      const value: unknown = JSON.parse(text.slice(start, end));
      if (value && typeof value === "object" && "tool" in value && isAgentBrowserTool(value.tool)) {
        parts.push(text.slice(rest, next), marker + '{"tool":"browser"}');
        rest = end;
      }
    } catch {
      // Leave non-JSON prose and unrelated tool handling to the existing parser.
    }
    next = text.indexOf(marker + "{", end);
  }
  return rest ? parts.join("") + text.slice(rest) : text;
}
