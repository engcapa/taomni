import { act, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useVaultStore } from "../../stores/vaultStore";
import { MfaSessionPane } from "./MfaSessionPane";

vi.mock("../../lib/usePluginFrontendRegistry", () => ({
  usePluginFrontendRegistry: () => ({ records: {}, pending: new Set(), status: "loading" }),
}));
vi.mock("./PluginTabPane", () => ({ PluginTabPane: () => <div role="dialog">Manager gate</div> }));

it("does not let a hidden MFA manager prompt for a password on top of Settings", () => {
  const manager = (active: boolean) => <MfaSessionPane tabId="mfa" active={active} view="manager" onStatusMessage={() => undefined} />;
  useVaultStore.setState({ state: "unlocked" });
  const view = render(manager(false));
  expect(screen.getByRole("dialog")).toBeInTheDocument();
  act(() => useVaultStore.setState({ state: "locked" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  view.rerender(manager(true));
  expect(screen.getByRole("dialog")).toBeInTheDocument();
  view.rerender(<MfaSessionPane tabId="floating" active view="floating" onExpand={() => undefined} />);
  expect(screen.getByRole("dialog")).toBeInTheDocument();
});
