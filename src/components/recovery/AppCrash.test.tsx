import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "../../lib/i18n";
import {
  APP_CRASH_RELOAD_COOLDOWN_MS,
  APP_CRASH_RELOAD_STORAGE_KEY,
  AppCrash,
} from "./AppCrash";

describe("AppCrash recovery UI", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-13T00:00:00Z"));
    window.sessionStorage.clear();
    window.localStorage.clear();
    setLocale("en");
  });

  afterEach(() => {
    cleanup();
    window.sessionStorage.clear();
    window.localStorage.clear();
    vi.useRealTimers();
  });

  it("renders three-part guidance, selectable details, and enforces 60s reload cooldown", () => {
    const onReload = vi.fn();
    render(
      <AppCrash
        phase="startup"
        error={new Error("Invalid recovery handshake")}
        componentStack="at Root"
        onReload={onReload}
      />,
    );

    expect(screen.getByTestId("app-crash")).toBeTruthy();
    expect(screen.getByTestId("app-crash-title")).toHaveTextContent("Taomni failed to start");
    expect(screen.getByTestId("app-crash-next-step")).toHaveTextContent(/Background terminals/);
    const detail = screen.getByTestId("app-crash-detail");
    expect(detail).toHaveTextContent("Invalid recovery handshake");
    expect(detail.className).toContain("select-text");

    const reloadBtn = screen.getByTestId("app-crash-reload");
    expect(reloadBtn).not.toBeDisabled();
    expect(reloadBtn).not.toHaveAttribute("aria-describedby");

    // Clicking reload stores timestamp, triggers reload, and enters 60s cooldown.
    fireEvent.click(reloadBtn);
    expect(onReload).toHaveBeenCalledTimes(1);
    expect(window.sessionStorage.getItem(APP_CRASH_RELOAD_STORAGE_KEY)).toBe(String(Date.now()));
    expect(reloadBtn).toBeDisabled();
    expect(reloadBtn).toHaveAttribute("aria-describedby", "app-crash-reload-cooldown");
    expect(screen.getByTestId("app-crash-reload-cooldown")).toHaveTextContent("60s");

    // Re-clicking during cooldown is ignored.
    fireEvent.click(reloadBtn);
    expect(onReload).toHaveBeenCalledTimes(1);

    // Countdown ticks down and re-enables reload after 60s.
    act(() => {
      vi.advanceTimersByTime(30_000);
    });
    expect(screen.getByTestId("app-crash-reload-cooldown")).toHaveTextContent("30s");

    act(() => {
      vi.advanceTimersByTime(30_000);
    });
    expect(screen.queryByTestId("app-crash-reload-cooldown")).toBeNull();
    expect(reloadBtn).not.toBeDisabled();
  });

  it("restores an active reload cooldown across page reloads via sessionStorage", () => {
    window.sessionStorage.setItem(APP_CRASH_RELOAD_STORAGE_KEY, String(Date.now() - 15_000));
    render(<AppCrash phase="ui" error={new Error("Render boom")} onReload={vi.fn()} />);

    const reloadBtn = screen.getByTestId("app-crash-reload");
    expect(reloadBtn).toBeDisabled();
    expect(screen.getByTestId("app-crash-reload-cooldown")).toHaveTextContent("45s");

    act(() => {
      vi.advanceTimersByTime(APP_CRASH_RELOAD_COOLDOWN_MS);
    });
    expect(reloadBtn).not.toBeDisabled();
  });

  it("copies details with temporary confirmation feedback and surfaces clipboard failure", async () => {
    const copySuccess = vi.fn(async () => undefined);
    const view = render(
      <AppCrash
        phase="ui"
        error={new Error("Crash detail payload")}
        onReload={vi.fn()}
        copyText={copySuccess}
      />,
    );

    const copyBtn = screen.getByTestId("app-crash-copy");
    await act(async () => {
      fireEvent.click(copyBtn);
    });
    expect(copySuccess).toHaveBeenCalledWith("Crash detail payload");
    expect(copyBtn).toHaveTextContent("Copied");
    expect(screen.getByTestId("app-crash-copy-status")).toHaveTextContent("Error details copied");

    act(() => {
      vi.advanceTimersByTime(1_600);
    });
    expect(copyBtn).toHaveTextContent("Copy details");

    // Failure path surfaces actionable copy failure guidance.
    const copyFail = vi.fn(async () => {
      throw new Error("denied");
    });
    view.rerender(
      <AppCrash
        phase="ui"
        error={new Error("Crash detail payload")}
        onReload={vi.fn()}
        copyText={copyFail}
      />,
    );
    await act(async () => {
      fireEvent.click(screen.getByTestId("app-crash-copy"));
    });
    expect(screen.getByTestId("app-crash-copy-status")).toHaveTextContent(/Select the error details below/);
  });
});
