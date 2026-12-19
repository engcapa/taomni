import { expect, it, vi } from "vitest";
import { t } from "../../lib/i18n";
import type { SessionConfig } from "../../lib/ipc";
import { sessionConnectItems } from "./SessionConnectMenu";

it.each(["SSH", "LocalShell", "WSL", "SFTP", "VNC", "RDP", "PostgreSQL"])(
  "keeps normal and one-time window launches distinct for %s", (session_type) => {
    const connect = vi.fn();
    const saved = { id: "saved", session_type } as SessionConfig;
    const [ordinary, detached] = sessionConnectItems(saved, connect, t);
    ordinary.onClick?.();
    detached.onClick?.();
    expect(connect.mock.calls).toEqual([[saved], [saved, "detached"]]);
  },
);

it.each(["Mail", "Redis", "Browser", "File"])("omits the separate window command for %s", (session_type) => {
  expect(sessionConnectItems({ session_type } as SessionConfig, vi.fn(), t)).toHaveLength(1);
});
