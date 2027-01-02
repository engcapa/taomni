import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { storage } from "../../lib/storage";
import { MFA_COMMITTED } from "../../lib/storageSignals";
import DetachedTool from "./DetachedTool";

vi.mock("./MfaSessionPane", () => ({ MfaSessionPane: () => <p>Manager</p> }));
vi.mock("./SocksCapSessionPane", () => ({ default: () => null }));
vi.mock("../tunnel/TunnelManager", () => ({ TunnelManager: () => null }));

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

it("reports local commits from a detached MFA manager only during its lifetime", () => {
  const wake = vi.spyOn(storage, "wake").mockResolvedValue();
  const view = render(<DetachedTool tab={{ type: "mfa", id: "mfa", title: "MFA", closable: true }} onClose={vi.fn()} />);
  expect(screen.getByText("Manager")).toBeInTheDocument();
  fireEvent(window, new Event(MFA_COMMITTED));
  expect(wake).toHaveBeenCalledWith("totp");
  view.unmount();
  fireEvent(window, new Event(MFA_COMMITTED));
  expect(wake).toHaveBeenCalledTimes(1);
});
