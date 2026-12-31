import { describe, expect, it } from "vitest";
import { session } from "../tests/sessionImportExport/harness";
import { browserUrlFromSession } from "../webLinks/savedSession";
import { parseCsvSessions, serializeCsvSessions } from "./csv";
import { parseTaomniSessions, serializeTaomniSessions } from "./portable";

const bookmark = session({
  name: "Reference, 文档",
  session_type: "Browser",
  username: null,
  options_json: "{}",
  auth_method: "None",
  host: "https://docs.example.test/" + "chapter/".repeat(90) + "end?q=x%20y,a#last",
  port: 0,
  group_path: "User sessions / Research / Guides",
});

describe.each([
  { format: "JSON", serialize: serializeTaomniSessions, parse: parseTaomniSessions },
  { format: "CSV", serialize: serializeCsvSessions, parse: parseCsvSessions },
])("Browser bookmark $format", ({ serialize, parse }) => {
  it("round-trips the full target, name, port and folder without marking a connection", () => {
    const saved = serialize([bookmark], null);
    expect(saved.text).toContain(bookmark.host);
    const result = parse(saved.text);
    expect(result.warnings).toEqual([]);
    expect(result.sessions).toHaveLength(1);
    expect(result.sessions[0]).toMatchObject({
      name: bookmark.name, host: bookmark.host, group_path: bookmark.group_path,
      session_type: "Browser", port: 0, last_connected_at: null,
    });
    expect(browserUrlFromSession(result.sessions[0])).toBe(bookmark.host);
  });

  it("preserves an explicit host port and retains the server hostname limit", () => {
    const { sessions } = parse(serialize([
      { ...bookmark, host: "docs.example.test", port: 8443 },
      session({ host: "x".repeat(600) }),
    ], null).text);
    expect(browserUrlFromSession(sessions[0])).toBe("https://docs.example.test:8443");
    expect(sessions[1].host).toHaveLength(512);
  });

  it("does not turn an oversized destination into a shorter link", () => {
    const huge = "https://example.test/" + "a".repeat(16_384) + "?private=tail";
    const { text } = serialize([{ ...bookmark, host: huge }, bookmark], null);
    expect(text).toContain(huge);
    const result = parse(text);
    expect(result.skipped).toBe(1);
    expect(result.warnings.join(" ")).not.toContain("private");
    expect(result.sessions.map((item) => item.host)).toEqual([bookmark.host]);
  });
});

it("preserves long legacy JSON bookmarks including the query and fragment", () => {
  const result = parseTaomniSessions(JSON.stringify([bookmark]));
  expect(result.sessions[0].host).toBe(bookmark.host);
});
