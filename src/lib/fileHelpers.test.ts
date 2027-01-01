// @vitest-environment jsdom

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { openBinaryFile, openTextFile, openTextFileWithName } from "./fileHelpers";
import { getAppPlatform } from "./runtime";

vi.mock("./ipc", () => ({}));
vi.mock("./runtime", () => ({
  getAppPlatform: vi.fn(() => "linux"),
  isTauriRuntime: () => true,
}));

const fixture = () => ({
  name: "portable.json",
  text: vi.fn(async () => '{"sessions":[]}'),
  arrayBuffer: vi.fn(async () => new Uint8Array([0, 255, 7]).buffer),
});

let requests: HTMLInputElement[];

function dispatch(input: HTMLInputElement, file?: ReturnType<typeof fixture>) {
  Object.defineProperty(input, "files", { configurable: true, value: file ? [file] : [] });
  input.dispatchEvent(new Event("change", { bubbles: true }));
}

beforeEach(() => {
  requests = [];
  vi.mocked(getAppPlatform).mockReturnValue("linux");
  vi.spyOn(HTMLInputElement.prototype, "click").mockImplementation(function (this: HTMLInputElement) {
    requests.push(this);
  });
});

afterEach(() => {
  window.dispatchEvent(new Event("pagehide"));
  requests.forEach(input => input.remove());
  vi.restoreAllMocks();
});

describe("session file chooser ownership", () => {
  it("keeps a hidden picker in its document across focus, blur and slow native selection", async () => {
    const pending = openTextFile(".json");
    const [input] = requests;
    expect(input.type).toBe("file");
    expect(input.accept).toBe("");
    expect(input.hidden).toBe(true);
    expect(input.parentElement).toBe(document.body);
    window.dispatchEvent(new Event("blur"));
    window.dispatchEvent(new Event("focus"));
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(input.isConnected).toBe(true);
    const file = fixture();
    dispatch(input, file);
    expect(input.isConnected).toBe(false);
    await expect(pending).resolves.toBe('{"sessions":[]}');
    dispatch(input, file);
    expect(file.text).toHaveBeenCalledTimes(1);
    expect(file.arrayBuffer).not.toHaveBeenCalled();
  });

  it("preserves non-Linux accept filters and the selected file name", async () => {
    vi.mocked(getAppPlatform).mockReturnValue("windows");
    const pending = openTextFileWithName(".json,.csv,text/csv");
    const [input] = requests;
    expect(input.accept).toBe(".json,.csv,text/csv");
    expect(input.isConnected).toBe(true);
    dispatch(input, fixture());
    await expect(pending).resolves.toEqual({ name: "portable.json", text: '{"sessions":[]}' });
    expect(input.isConnected).toBe(false);
  });

  it("isolates a cancelled request from its binary retry and ignores late changes", async () => {
    const first = openTextFileWithName(".json");
    const [cancelled] = requests;
    expect(cancelled.isConnected).toBe(true);
    cancelled.dispatchEvent(new Event("cancel"));
    await expect(first).resolves.toBeNull();
    expect(cancelled.isConnected).toBe(false);
    const pending = openBinaryFile(".zip");
    const file = fixture();
    dispatch(cancelled, file);
    expect(file.text).not.toHaveBeenCalled();
    const input = requests[1];
    expect(input.isConnected).toBe(true);
    dispatch(input, file);
    await expect(pending).resolves.toEqual(new Uint8Array([0, 255, 7]).buffer);
    expect(input.isConnected).toBe(false);
    expect(file.arrayBuffer).toHaveBeenCalledTimes(1);
  });

  it("settles an empty selection and releases the listener immediately", async () => {
    const pending = openTextFile(".json");
    dispatch(requests[0]);
    await expect(pending).resolves.toBeNull();
    const late = fixture();
    dispatch(requests[0], late);
    expect(late.text).not.toHaveBeenCalled();
  });

  it("does not import into a document that has gone away", async () => {
    const pending = openTextFile(".json");
    expect(requests[0].isConnected).toBe(true);
    window.dispatchEvent(new Event("pagehide"));
    await expect(pending).resolves.toBeNull();
    const late = fixture();
    dispatch(requests[0], late);
    expect(late.text).not.toHaveBeenCalled();
    expect(requests[0].isConnected).toBe(false);
  });

  it("releases the picker even if reading the file fails", async () => {
    const file = fixture();
    file.text.mockRejectedValue(new Error("File unavailable"));
    const pending = openTextFile(".json");
    dispatch(requests[0], file);
    await expect(pending).rejects.toThrow("File unavailable");
    expect(requests[0].isConnected).toBe(false);
    dispatch(requests[0], fixture());
    expect(file.text).toHaveBeenCalledTimes(1);
  });

  it("releases an input on a synchronous chooser error", async () => {
    vi.mocked(HTMLInputElement.prototype.click).mockImplementationOnce(function (this: HTMLInputElement) {
      requests.push(this);
      throw new Error("Cannot show file picker");
    });
    await expect(openBinaryFile(".zip")).rejects.toThrow("Cannot show file picker");
    expect(requests[0].isConnected).toBe(false);
    const file = fixture();
    dispatch(requests[0], file);
    expect(file.arrayBuffer).not.toHaveBeenCalled();
  });
});
