import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ipcMocks, renderEditor } from "./harness";

export function registerSessionCreationCases() {
  it("holds a single submission across the two open actions, cancel and Ctrl+S", async () => {
    let finish!: () => void;
    ipcMocks.saveSession.mockReturnValue(new Promise<void>((resolve) => { finish = resolve; }));
    ipcMocks.listSessions.mockImplementation(async () => [ipcMocks.saveSession.mock.calls[0][0]]);
    const onCreated = vi.fn();
    const { onClose } = renderEditor(undefined, { initialProto: "Shell", onCreated });
    fireEvent.click(screen.getByTestId("session-create-open"));
    fireEvent.click(screen.getByTestId("session-create-detached"));
    fireEvent.keyDown(screen.getByTestId("session-editor"), { ctrlKey: true, key: "s" });
    fireEvent.keyDown(screen.getByTestId("session-editor"), { key: "Escape" });
    expect(screen.getByTestId("session-create-open")).toHaveAttribute("aria-busy", "true");
    expect(onClose).not.toHaveBeenCalled();
    expect(onCreated).not.toHaveBeenCalled();
    await act(async () => finish());
    expect(ipcMocks.saveSession).toHaveBeenCalledOnce();
    expect(onClose).toHaveBeenCalledOnce();
    expect(onCreated).toHaveBeenCalledExactlyOnceWith(ipcMocks.saveSession.mock.calls[0][0], {
      requestId: expect.any(String), placement: "main",
    });
  });

  it.each(["listSessions", "listSessionGroups"] as const)("retries only the read after %s fails", async (method) => {
    const onCreated = vi.fn();
    ipcMocks.listSessions.mockImplementation(async () => [ipcMocks.saveSession.mock.calls[0][0]]);
    ipcMocks[method].mockRejectedValueOnce(new Error("offline"));
    const { onClose } = renderEditor(undefined, { initialProto: "Shell", onCreated });
    fireEvent.click(screen.getByTestId("session-create-detached"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Saved, but refresh failed");
    expect(onCreated).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("session-save"));
    await waitFor(() => expect(onCreated).toHaveBeenCalledOnce());
    expect(onCreated.mock.calls[0][1].placement).toBe("detached");
    expect(ipcMocks.saveSession).toHaveBeenCalledOnce();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("validates both actions before any write or connection", () => {
    const onCreated = vi.fn();
    renderEditor(undefined, { onCreated });
    for (const id of ["session-create-open", "session-create-detached"]) {
      fireEvent.click(screen.getByTestId(id));
      expect(screen.getByTestId("session-host")).toHaveFocus();
    }
    expect(ipcMocks.saveSession).not.toHaveBeenCalled();
    expect(onCreated).not.toHaveBeenCalled();
  });

  it("reconciles an interrupted response by ID without writing credentials again", async () => {
    ipcMocks.saveSession.mockRejectedValueOnce(new Error("transport interrupted"));
    ipcMocks.listSessions.mockRejectedValueOnce(new Error("offline"))
      .mockImplementation(async () => [ipcMocks.saveSession.mock.calls[0][0]]);
    const onCreated = vi.fn();
    renderEditor(undefined, { initialProto: "RDP", onCreated });
    fireEvent.change(screen.getByLabelText("Remote host"), { target: { value: "example.org" } });
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "private-text" } });
    const save = screen.getByRole("checkbox", { name: /save in vault/i }) as HTMLInputElement;
    if (!save.checked) fireEvent.click(save);
    fireEvent.click(screen.getByTestId("session-create-open"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Save status unknown");
    expect(onCreated).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("session-save"));
    await waitFor(() => expect(onCreated).toHaveBeenCalledOnce());
    expect(ipcMocks.vaultPut).toHaveBeenCalledOnce();
    expect(ipcMocks.saveSession).toHaveBeenCalledOnce();
    expect(onCreated.mock.calls[0][0]).toEqual(ipcMocks.saveSession.mock.calls[0][0]);
  });

  it("redacts credentials in Vault errors and allows an explicit retry", async () => {
    const onCreated = vi.fn();
    renderEditor(undefined, { initialProto: "RDP", onCreated });
    ipcMocks.vaultPut.mockRejectedValueOnce(new Error("rejected private-text"));
    fireEvent.change(screen.getByLabelText("Remote host"), { target: { value: "example.org" } });
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "private-text" } });
    const save = screen.getByRole("checkbox", { name: /save in vault/i }) as HTMLInputElement;
    if (!save.checked) fireEvent.click(save);
    fireEvent.click(screen.getByTestId("session-create-open"));
    const alert = await screen.findByRole("alert");
    expect(alert).not.toHaveTextContent("private-text");
    expect(ipcMocks.saveSession).not.toHaveBeenCalled();
    expect(onCreated).not.toHaveBeenCalled();
    ipcMocks.listSessions.mockImplementation(async () => [ipcMocks.saveSession.mock.calls[0][0]]);
    fireEvent.click(screen.getByTestId("session-create-open"));
    await waitFor(() => expect(onCreated).toHaveBeenCalledOnce());
    expect(ipcMocks.saveSession).toHaveBeenCalledOnce();
  });
}
