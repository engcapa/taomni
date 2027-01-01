import "./vite-plugins/devProxyDefaults";
import { defineConfig } from "vite";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { resolve } from "path";
import { readFileSync } from "fs";
import { sshProxyPlugin } from "./vite-plugins/sshProxy";
import { sftpProxyPlugin } from "./vite-plugins/sftpProxy";
import { rdpProxyPlugin } from "./vite-plugins/rdpProxy";
import { vncProxyPlugin } from "./vite-plugins/vncProxy";
import { screenshotOcrPlugin } from "./vite-plugins/screenshotOcr";
import { moduleSandboxDocuments } from "./vite-plugins/moduleSandboxDocuments";

const isTauriBuild = !!process.env.TAURI_ENV_PLATFORM;

const devPort = isTauriBuild ? 1980 : 5000;

const pkg = JSON.parse(readFileSync(resolve(__dirname, "package.json"), "utf-8")) as {
  version: string;
};

export default defineConfig(({ command, mode, isPreview }) => ({
  plugins: [tailwindcss(), react(), moduleSandboxDocuments(), ...(mode === "qa" || (command === "serve" && !isPreview) ? [screenshotOcrPlugin()] : []), ...(isTauriBuild ? [] : [sshProxyPlugin(), sftpProxyPlugin(), rdpProxyPlugin(), vncProxyPlugin()])],
  clearScreen: false,
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
    // Default dev serves browser QA too. Preview must retain the built mode;
    // custom non-QA build modes must not re-enable full-history observation.
    __TAOMNI_TERMINAL_TEXT_MIRROR__: JSON.stringify(
      mode === "qa" || (command === "serve" && !isPreview),
    ),
    // ED-PARITY-002: the isolated QA build (`pnpm build --mode qa`) is the only
    // bundle that can install the save-race probe control object. Normal builds
    // compile the install branch away, so there is no runtime entry to it.
    __TAOMNI_QA_SAVE_GATE__: JSON.stringify(mode === "qa"),
    __TAOMNI_QA_BROWSER__: JSON.stringify(mode === "qa"),
    __TAOMNI_BROWSER_FIXTURES__: JSON.stringify(!isTauriBuild && (mode === "qa" || (command === "serve" && !isPreview))),
    __TAOMNI_QA_COMPLETION_OBSERVATION__: JSON.stringify(mode === "qa"),
    __TAOMNI_QA_UPDATER__: JSON.stringify(mode === "qa"),
    __TAOMNI_BUNDLED_VNC_VIEWER__: JSON.stringify(mode === "qa" || (command === "serve" && !isPreview && !isTauriBuild)),
    __TAOMNI_BUNDLED_RDP_VIEWER__: JSON.stringify(mode === "qa" || (command === "serve" && !isPreview && !isTauriBuild)),
    __TAOMNI_BUNDLED_MAIL_RENDERER__: JSON.stringify(mode === "qa" || (command === "serve" && !isPreview && !isTauriBuild)),
    __TAOMNI_BUNDLED_MFA_RENDERER__: JSON.stringify(mode === "qa" || (command === "serve" && !isPreview && !isTauriBuild)),
    __TAOMNI_BUNDLED_SOCKSCAP_RENDERER__: JSON.stringify(mode === "qa" || (command === "serve" && !isPreview && !isTauriBuild)),
    __TAOMNI_BUNDLED_SERVER_SETTINGS__: JSON.stringify(mode === "qa" || (command === "serve" && !isPreview && !isTauriBuild)),
    __TAOMNI_BUNDLED_SCREENSHOT_MEDIA__: JSON.stringify(mode === "qa" || (command === "serve" && !isPreview)),
    // Screenshot overlay startup marks (P0-0b): read by native QA only.
    __TAOMNI_QA_OVERLAY_TIMING__: JSON.stringify(mode === "qa"),
    // Issue #869: installs the hidden approval probe chord in the isolated QA
    // bundle and in the browser preview server (the two QA surfaces). Normal
    // production builds compile the install branch away.
    __TAOMNI_QA_AGENT_APPROVAL_PROBE__: JSON.stringify(
      mode === "qa" || (command === "serve" && !isPreview),
    ),
  },
  optimizeDeps: {
    // Keep qa-ui-auto startup from crawling the entire dependency graph in
    // constrained workspaces. Explicitly optimize only the top-level packages
    // that need pre-bundling; other imports remain Vite-served modules.
    noDiscovery: true,
    include: [
      "zmodem.js",
      "tesseract.js",
      ...(isTauriBuild ? [] : ["utif2"]),
      "react",
      "react-dom",
      "react-dom/client",
      // The icon barrel otherwise fans out into thousands of module requests
      // before the app can mount, exhausting cold-start waits on hosted Windows.
      "lucide-react",
      "gifenc",
      // react-konva's ESM entry imports named exports from the CommonJS
      // scheduler package. Optimizing the top-level entry lets Vite bundle
      // that nested dependency and synthesize the browser-safe exports.
      "react-konva",
      // The database workspace is lazy-loaded; its formatter imports the
      // CommonJS nearley parser, which needs ESM interop in browser preview.
      "sql-formatter",
      // Mermaid is loaded only when a document actually contains a diagram.
      // Its graph includes CommonJS dayjs/plugins; with discovery disabled,
      // serving those raw modules fails before any diagram can render.
      "mermaid",
    ],
    // In browser preview the Tauri plugins are aliased to stubs; keep the dep
    // optimizer from pre-bundling the real packages (whose imports reference
    // core exports the stub intentionally omits).
    exclude: isTauriBuild ? [] : ["@tauri-apps/plugin-notification", "@tauri-apps/plugin-shell", "@tauri-apps/plugin-dialog"],
    // Match the production floor for dependency pre-bundles. xterm's
    // DECRQM/requestMode path is exercised by `vi`, so dev output needs the
    // same parser-safe target as packaged builds.
    rolldownOptions: {
      transform: {
        target: "es2020",
      },
    },
  },
  // Tauri ships with the system WebView. macOS 13.2.x uses a WKWebView roughly
  // equivalent to Safari 16.3, which can white-screen on untransformed ES2022
  // syntax such as class static initialization blocks emitted by dependencies.
  // Keep this no lower than ES2020: older down-leveling previously broke xterm's
  // DECRQM/requestMode path used by `vi` on some SSH servers.
  build: {
    target: ["es2020", "safari16"],
  },
  resolve: {
    alias: isTauriBuild
      ? {}
      : {
          "@tauri-apps/api/window": resolve(__dirname, "src/stubs/tauri-window.ts"),
          "@tauri-apps/api/core": resolve(__dirname, "src/stubs/tauri-core.ts"),
          "@tauri-apps/api/event": resolve(__dirname, "src/stubs/tauri-event.ts"),
          "@tauri-apps/plugin-shell": resolve(__dirname, "src/stubs/tauri-shell.ts"),
          "@tauri-apps/plugin-notification": resolve(__dirname, "src/stubs/tauri-notification.ts"),
          "@tauri-apps/plugin-dialog": resolve(__dirname, "src/stubs/tauri-dialog.ts"),
          "react-reconciler/constants.js": resolve(__dirname, "src/stubs/react-reconciler-constants.ts"),
        },
  },
  server: {
    port: devPort,
    strictPort: true,
    host: "0.0.0.0",
    allowedHosts: true,
    hmr: true,
    // qa-ui-auto runner writes failure HTML/screenshots into qa-ui-auto-report/
    // during runs; without this ignore every artifact triggers a full reload
    // and tears down the page mid-case.
    watch: {
      ignored: [
        "**/qa-ui-auto-report/**",
        "**/qa-ui-auto-tests/**",
        // Catalog and design writes also invalidate the entry module through
        // dev plugins. They are not renderer inputs and must not interrupt QA.
        "**/.agents/skills/qa-ui-auto/references/**",
        "**/docs-feature/**",
        "**/docs-issue/**",
        // Replit keeps a large Cargo registry under the workspace's .local
        // tree. It is not frontend source and can exhaust Linux inotify
        // watchers during Vite startup.
        "**/.local/**",
        "**/src-tauri/target/**",
      ],
    },
  },
}));
