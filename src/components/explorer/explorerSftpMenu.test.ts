import { afterEach, expect, it, vi } from "vitest";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useAppStore } from "../../stores/appStore";
import { useSftpStore } from "../../stores/sftpStore";
import type { Tab } from "../../types";
import { openSftpMenus, sftpDestinations } from "./explorerSftpMenu";

vi.mock("../../lib/appDialogs", () => ({ confirmAppDialog: vi.fn() }));
const label = (_zh: string, en: string) => en;
const tab: Tab = {
  id: "ssh", title: "Build", type: "terminal", closable: true,
  ssh: { host: "test", port: 22, username: "qa", authMethod: "Password", authData: null },
};
const paths = ["/local/a", "/local/b"];
const send = vi.fn();
const notify = vi.fn();
const menu = () => openSftpMenus(paths, label, send, notify, false)[0].children!;
afterEach(() => {
  vi.clearAllMocks();
  useAppStore.setState({ tabs: [], cwdByTab: {} });
  useSftpStore.setState({ sessions: {} });
});

it("offers tmp only with a Unix remote path and never guesses an unknown terminal directory", () => {
  const ids = (cwd?: string, home?: string) => sftpDestinations(cwd, home, label).map((item) => item.testId);
  expect(ids("/srv/data")).toEqual([
    "explorer-sftp-terminal", "explorer-sftp-home", "explorer-sftp-tmp", "explorer-sftp-other",
  ]);
  expect(ids(undefined, "/home/qa")).toContain("explorer-sftp-tmp");
  for (const cwd of [undefined, "/C:/work", "D:\\work", "/d/work", "//server/share"]) {
    expect(ids(cwd)).not.toContain("explorer-sftp-tmp");
  }
  expect(ids("/work", "/C:/Users/qa")).not.toContain("explorer-sftp-tmp");
  expect(sftpDestinations(undefined, null, label)[0].disabled).toBe(true);
});

it("reads the latest cwd and home at menu open, then retains the confirmed target", async () => {
  useAppStore.setState({ tabs: [tab], cwdByTab: { ssh: "/srv/one" } });
  const session = useSftpStore.getState().ensureSession("attached-ssh");
  useSftpStore.setState({ sessions: { "attached-ssh": {
    ...session, attached: true, homeDir: "/home/qa", remote: { ...session.remote, path: "/wrong" },
  } } });
  expect(menu()[1].label).toContain("/home/qa");
  expect(menu()[0].label).toContain("/srv/one");
  useAppStore.getState().setTabCwd("ssh", "/srv/two");
  vi.mocked(confirmAppDialog).mockResolvedValueOnce(true);
  menu()[0].onClick!();
  useAppStore.getState().setTabCwd("ssh", "/srv/three");
  await vi.waitFor(() => expect(send).toHaveBeenCalledExactlyOnceWith({
    tab, kind: "open", remoteDir: { kind: "terminal", cwd: "/srv/two" },
  }, paths));
});

it("discards cancelled or stale shortcuts and stages Other without an upload confirmation", async () => {
  useAppStore.setState({ tabs: [tab], cwdByTab: { ssh: "/srv" } });
  vi.mocked(confirmAppDialog).mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  menu()[1].onClick!();
  await Promise.resolve();
  expect(send).not.toHaveBeenCalled();
  menu()[2].onClick!();
  useAppStore.setState({ tabs: [] });
  await vi.waitFor(() => expect(notify).toHaveBeenCalledOnce());
  expect(send).not.toHaveBeenCalled();
  useAppStore.setState({ tabs: [tab] });
  menu().at(-1)!.onClick!();
  expect(send).toHaveBeenCalledExactlyOnceWith({ tab, kind: "open", remoteDir: null }, paths);
  expect(confirmAppDialog).toHaveBeenCalledTimes(2);
});
