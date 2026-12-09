import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import { readFileSync } from "fs";
import { resolve } from "path";

const pkg = JSON.parse(readFileSync(resolve(__dirname, "package.json"), "utf-8")) as {
  version: string;
};

export default defineConfig(({ mode }) => ({
  plugins: [react()],
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
    __TAOMNI_TERMINAL_TEXT_MIRROR__: JSON.stringify(mode === "qa"),
    // Unit tests exercise the probe module directly; the QA-only self-install
    // branch stays compiled out (the mounted gate test installs it explicitly).
    __TAOMNI_QA_SAVE_GATE__: JSON.stringify(false),
    __TAOMNI_QA_COMPLETION_OBSERVATION__: JSON.stringify(false),
    __TAOMNI_QA_UPDATER__: JSON.stringify(false),
    __TAOMNI_BUNDLED_VNC_VIEWER__: JSON.stringify(true),
    __TAOMNI_BUNDLED_RDP_VIEWER__: JSON.stringify(true),
    __TAOMNI_BUNDLED_MAIL_RENDERER__: JSON.stringify(true),
    __TAOMNI_BUNDLED_MFA_RENDERER__: JSON.stringify(true),
    __TAOMNI_BUNDLED_SOCKSCAP_RENDERER__: JSON.stringify(true),
    __TAOMNI_BUNDLED_SERVER_SETTINGS__: JSON.stringify(true),
    __TAOMNI_QA_OVERLAY_TIMING__: JSON.stringify(true),
    // The bridge must not install the approval probe during unit tests; probe
    // tests install it explicitly.
    __TAOMNI_QA_AGENT_APPROVAL_PROBE__: JSON.stringify(false),
  },
  test: {
    environment: "jsdom",
    setupFiles: ["src/test/setup.ts"],
    testTimeout: 15_000,
    maxWorkers: 4,
    // .claude/worktrees holds parallel git worktrees for other branches
    // (Claude Code's worktree feature). They each carry their own
    // node_modules with a *different* React copy, which makes vitest
    // pick up two `react` instances and crash hooks at runtime. Skip.
    exclude: [
      "**/node_modules/**",
      "**/dist/**",
      "**/.{idea,git,cache,output,temp}/**",
      "**/.claude/worktrees/**",
      // Retained fixtures / baseline checkouts are evidence, not current tests.
      "**/qa-ui-auto-report/**",
      // These contracts use node:test and run with `pnpm test:tools`.
      "scripts/*.test.mjs",
      ".github/scripts/*.test.mjs",
    ],
  },
}));
