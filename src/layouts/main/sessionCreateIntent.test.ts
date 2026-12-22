import { expect, it } from "vitest";
import type { SessionConfig } from "../../lib/ipc";
import { afterJump, createdTabFields, opensAsSftp, queuedCreation, tabLaunch } from "./sessionCreateIntent";

it("keeps folder paths private to the confirmed SFTP launch through jump authentication", () => {
  const saved = { id: "ssh", session_type: "SSH", options_json: "{}" } as SessionConfig;
  const paths = ["/tmp/one", "/tmp/two"];
  const request = queuedCreation(saved, { placement: "direct", requestId: "send", sftpUploadPaths: paths });
  const normal = queuedCreation(saved, { placement: "direct", requestId: "connect" });
  expect(opensAsSftp(request)).toBe(true);
  expect(opensAsSftp(normal)).toBe(false);
  expect(opensAsSftp(saved)).toBe(false);

  const resolved = afterJump(request, { ...request, options_json: '{"networkSettings":{}}' });
  expect(opensAsSftp(resolved)).toBe(true);
  expect(createdTabFields(request, "stale")).toEqual({});
  const tab = {
    id: "upload", type: "sftp" as const, title: "SFTP", sessionId: saved.id, closable: true,
    ...createdTabFields(resolved, "upload"),
  };
  expect(tabLaunch(tab)?.sftpUploadPaths).toEqual(paths);
  expect(tabLaunch({ ...tab, id: "different" })).toBeUndefined();
  expect(tabLaunch({ ...tab, sessionId: "different" })).toBeUndefined();
  expect(createdTabFields(resolved, "repeat")).toEqual({});
  expect(JSON.stringify([resolved, tab])).not.toContain("/tmp/");
  expect(saved.session_type).toBe("SSH");
});
