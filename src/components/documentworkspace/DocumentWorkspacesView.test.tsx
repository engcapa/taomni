import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const createWorkspaceDocument = vi.fn(async () => undefined);
const chooseWorkspaceDocument = vi.fn(async () => undefined);
vi.mock("../../lib/openFile/createWorkspaceDocument", async (original) => ({
  ...(await original<typeof import("../../lib/openFile/createWorkspaceDocument")>()),
  createWorkspaceDocument: (...args: unknown[]) => createWorkspaceDocument(...(args as [])),
}));
vi.mock("../../lib/openFile/chooseWorkspaceDocument", () => ({
  chooseWorkspaceDocument: (...args: unknown[]) => chooseWorkspaceDocument(...(args as [])),
}));

const { DocumentWorkspacesView } = await import("./DocumentWorkspacesView");

describe("DocumentWorkspacesView", () => {
  beforeEach(() => vi.clearAllMocks());
  afterEach(cleanup);

  it.each(["cancel", "moved", "switched"])("restores only the owning picker's focus on %s", async (outcome) => {
    let finish!: () => void;
    chooseWorkspaceDocument.mockImplementationOnce(() => new Promise<undefined>((resolve) => {
      finish = () => resolve(undefined);
    }));
    const view = render(<DocumentWorkspacesView workspace="taoffice-word" />);
    const open = screen.getByTestId("taoffice-open-file");
    fireEvent.click(open);
    expect(open).toBeDisabled();
    const menu = screen.getByTestId("taoffice-main-menu");
    if (outcome === "moved") menu.focus();
    if (outcome === "switched") view.rerender(<DocumentWorkspacesView workspace="taoffice-excel" />);
    await act(async () => finish());
    expect(screen.getByTestId("taoffice-open-file")).toBeEnabled();
    if (outcome === "cancel") expect(open).toHaveFocus();
    if (outcome === "moved") expect(menu).toHaveFocus();
    if (outcome === "switched") expect(screen.getByTestId("taoffice-open-file")).not.toHaveFocus();
  });

  it("offers New beside Open in an empty Word workspace", () => {
    render(<DocumentWorkspacesView workspace="taoffice-word" />);
    const toolbar = screen.getByTestId("taoffice-workspace-toolbar");
    fireEvent.click(within(toolbar).getByTestId("taoffice-new-file"));
    expect(createWorkspaceDocument).toHaveBeenCalledWith("taoffice-word", expect.any(HTMLButtonElement),
      expect.any(Function), expect.any(Function), { nearPath: undefined });
    expect(chooseWorkspaceDocument).not.toHaveBeenCalled();
    expect(within(toolbar).getByTestId("taoffice-open-file")).toBeTruthy();
  });

  it("lists New first in the main menu's File group", () => {
    render(<DocumentWorkspacesView workspace="taoffice-excel" />);
    fireEvent.click(screen.getByTestId("taoffice-main-menu"));
    fireEvent.click(screen.getByTestId("taoffice-menu-file"));
    fireEvent.click(screen.getByTestId("taoffice-menu-new"));
    expect(createWorkspaceDocument).toHaveBeenCalledWith("taoffice-excel", expect.anything(),
      expect.any(Function), expect.any(Function), { nearPath: undefined });
  });

  it("keeps Open only where the workspace has no blank format", () => {
    render(<DocumentWorkspacesView workspace="taoffice-video" />);
    expect(screen.queryByTestId("taoffice-new-file")).toBeNull();
    expect(screen.getByTestId("taoffice-open-file")).toBeTruthy();
  });
});
