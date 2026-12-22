import { expect, it } from "vitest";
import type { SessionConfig } from "../../lib/ipc";
import type { Tab } from "../../types";
import { sftpTargets } from "./explorerSftp";

const server = {
  id: "server", name: "Build", host: "build.example.org", username: "deploy",
  group_path: "Team/Lab", session_type: "SSH", port: 22,
} as SessionConfig;
const tab: Tab = {
  id: "first", sessionId: server.id, title: server.name, closable: true, type: "terminal",
  ssh: { host: server.host, port: 22, username: "deploy", authMethod: "Password", authData: null },
};

it("lists independent SSH tabs and removes their saved duplicate even during search", () => {
  const second = { ...tab, id: "second" };
  const hidden = { ...tab, id: "hidden", ssh: { ...tab.ssh!, optionsJson: '{"sshBrowser":"disabled"}' } };
  const result = sftpTargets([tab, second, hidden, { ...tab, id: "local", ssh: undefined }], [
    server, { ...server, id: "other", session_type: "RDP" },
  ], "build");
  expect(result.open).toEqual([tab, second]);
  expect(result.tree.folders).toEqual([]);
});

it.each(["team", "LAB", "BUILD", "example.org", "deploy"])("retains parent groups for %s", (query) => {
  const { tree } = sftpTargets([], [server], query);
  expect(tree.folders[0]).toMatchObject({ name: "Team", folders: [{ name: "Lab", sessions: [server] }] });
});
