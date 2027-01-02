import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
vi.mock("../../lib/openFile/documentPolicy", () => ({
  documentPreferenceVersion: () => "0",
  listenDocumentPreference: async () => () => {},
  prepareDocumentPreference: async () => ({
    migration: "pending", stored: false, scripts: false, revision: "pending:0", authorScriptsAllowed: false,
  }),
}));
vi.mock("./AppProxyPanel", () => ({ AppProxyPanel: ({ value, onSave }: { value: { host: string }; onSave: (value: object) => Promise<void> }) => <input data-testid="feature-custom-proxy-host" value={value.host} onChange={(event) => { void onSave({ ...value, host: event.target.value }); }} /> }));
import { setLocale } from "../../lib/i18n";
import { getAppPlatform } from "../../lib/runtime";
import { FILE_OPEN_PREFERENCES_KEY, resetFileOpenPreferences, useFileOpenPreferences } from "../../lib/openFile/preferences";
import { clearPendingSettingsSection, consumePendingSettingsSection } from "../../lib/settingsNavigation";
import { FileOpenSettings } from "./FileOpenSettings";

beforeEach(() => { setLocale("en"); resetFileOpenPreferences(); clearPendingSettingsSection(); });
afterEach(() => cleanup());

describe("global file-opening settings", () => {
  it("persists handlers, Markdown and editor preferences immediately and resets only those controls", () => {
    render(<FileOpenSettings />);
    fireEvent.click(screen.getByTestId("file-open-default-system"));
    fireEvent.change(screen.getByTestId("file-open-association-svg"), { target: { value: "workspace" } });
    fireEvent.change(screen.getByTestId("file-open-image-dir"), { target: { value: "images" } });
    fireEvent.change(screen.getByTestId("file-open-image-template"), { target: { value: "paste-{date}-{time}.png" } });
    fireEvent.click(screen.getByTestId("file-open-convert-tables"));
    fireEvent.click(screen.getByTestId("file-open-wrap"));
    fireEvent.change(screen.getByTestId("file-open-font-size"), { target: { value: "16" } });
    expect(JSON.parse(localStorage.getItem(FILE_OPEN_PREFERENCES_KEY)!)).toMatchObject({
      defaultHandler: "system", associations: { svg: "workspace" }, markdownImageDir: "images",
      markdownImageTemplate: "paste-{date}-{time}.png",
      convertTables: false, wrap: false, fontSize: 16,
    });
    fireEvent.click(screen.getByTestId("file-open-settings-reset"));
    expect(useFileOpenPreferences.getState()).toMatchObject({ defaultHandler: "taomni", associations: {}, markdownImageDir: "assets", wrap: true, fontSize: 13 });
    expect(screen.getByTestId("file-open-default-taomni")).toHaveAttribute("aria-checked", "true");
  });

  it("allows real clear-then-type replacements without reinserting validated defaults", () => {
    render(<FileOpenSettings />);
    for (const [testId, value] of [["file-open-image-dir", "images"], ["file-open-image-template", "paste-{date}-{time}.png"], ["file-open-font-size", "16"], ["file-open-office-limit", "192"]]) {
      const input = screen.getByTestId(testId) as HTMLInputElement;
      fireEvent.change(input, { target: { value: "" } });
      expect(input.value).toBe("");
      fireEvent.change(input, { target: { value } });
      expect(input.value).toBe(value);
    }
    expect(useFileOpenPreferences.getState()).toMatchObject({ markdownImageDir: "images", markdownImageTemplate: "paste-{date}-{time}.png", fontSize: 16, officeOpenMiB: 192 });
    fireEvent.click(screen.getByTestId("file-open-settings-reset"));
    expect(screen.getByTestId("file-open-image-dir")).toHaveValue("assets");
    expect(screen.getByTestId("file-open-font-size")).toHaveValue(13);
    expect(screen.getByTestId("file-open-office-limit")).toHaveValue(128);
  });
  it("changes individual extensions without replacing their group and rejects invalid keys", () => {
    render(<FileOpenSettings />);
    fireEvent.change(screen.getByTestId("file-open-extension"), { target: { value: "../txt" } });
    fireEvent.click(screen.getByTestId("file-open-association-add"));
    expect(screen.getByRole("alert")).toHaveTextContent("valid file extension");
    fireEvent.change(screen.getByTestId("file-open-extension"), { target: { value: ".TXT" } });
    fireEvent.change(screen.getByTestId("file-open-extension-handler"), { target: { value: "system" } });
    fireEvent.click(screen.getByTestId("file-open-association-add"));
    expect(useFileOpenPreferences.getState().associations).toEqual({ txt: "system" });
    expect(screen.getByTestId("file-open-association-text")).toHaveValue("mixed");
  });

  it("shows the offline document preference inline without requesting a browser identity or changing proxies", async () => {
    localStorage.setItem("taomni.appProxy", "unchanged");
    render(<FileOpenSettings />);
    // The legacy network and identity settings stay absent.
    expect(screen.queryByTestId("file-open-html-scripts")).toBeNull();
    expect(screen.queryByTestId("file-open-html-network")).toBeNull();
    expect(screen.queryByTestId("html-preview-proxy-mode")).toBeNull();
    expect(screen.queryByTestId("feature-custom-proxy-host")).toBeNull();
    expect(screen.getByTestId("file-open-association-html")).toBeInTheDocument();
    expect(screen.getByRole("option", { name: /Local HTML document/ })).toBeInTheDocument();
    expect(await screen.findByTestId("local-document-scripts")).toHaveAttribute("aria-checked", "false");
    expect(screen.getByTestId("file-open-local-html-settings")).toHaveTextContent("Remote images");
    expect(screen.getByTestId("local-html-access")).toHaveTextContent("Mail attachments and temporary copies stay offline");
    expect(screen.queryByTestId("browser-local-html-proxy-mode")).toBeNull();
    expect(consumePendingSettingsSection()).toBeNull();
    expect(localStorage.getItem("taomni.appProxy")).toBe("unchanged");
  });
  it("uses the reviewed Chinese prototype labels", () => {
    setLocale("zh-CN");
    render(<FileOpenSettings />);
    expect(screen.getByRole("heading", { name: "文件与打开方式" })).toBeInTheDocument();
    const gesture = getAppPlatform() === "macos" ? "⌘双击" : "Ctrl+双击";
    expect(screen.getByRole("radiogroup", { name: "双击文件时" }))
      .toHaveAccessibleDescription(`${gesture} 使用另一种打开方式`);
    expect(screen.getByTestId("file-open-alternative-hint")).not.toHaveTextContent("Ctrl/⌘");
    expect(screen.getByRole("heading", { name: "本地 HTML" })).toBeInTheDocument();
    expect(screen.getByTestId("file-open-local-html-settings")).toHaveTextContent("本地 HTML 在独立文档中离线打开");
    expect(screen.getByRole("option", { name: /本地 HTML 文档/ })).toBeInTheDocument();
    expect(screen.getByTestId("local-html-access")).toHaveTextContent("邮件附件和临时副本始终离线，禁止执行脚本");
  });
});
