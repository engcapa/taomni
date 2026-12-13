import "./lib/webviewCompat";
// Must stay the first app module: the overlay starts loading its base image
// before React and the UI modules below are evaluated.
import { SCREENSHOT_OVERLAY_BOOT, markOverlayStartup } from "./screenshotOverlayBoot";
import React from "react";
import ReactDOM from "react-dom/client";
import "./index.css";
import { AppCrash } from "./components/recovery/AppCrash";
import { installGlobalErrorHandlers, reportFrontendError } from "./lib/frontendDiagnostics";

installGlobalErrorHandlers();

interface RootErrorBoundaryState {
  error: unknown;
  componentStack: string;
}

class RootErrorBoundary extends React.Component<{ children: React.ReactNode }, RootErrorBoundaryState> {
  state: RootErrorBoundaryState = { error: null, componentStack: "" };

  static getDerivedStateFromError(error: unknown): RootErrorBoundaryState {
    return { error, componentStack: "" };
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo) {
    const componentStack = info.componentStack ?? "";
    console.error("[ui] React render failed", error, componentStack);
    reportFrontendError({ phase: "ui", error, componentStack });
    this.setState({ componentStack });
  }

  render() {
    if (this.state.error) {
      return (
        <AppCrash
          error={this.state.error}
          componentStack={this.state.componentStack}
          phase="ui"
        />
      );
    }
    return this.props.children;
  }
}

function renderStartupCrash(error: unknown): void {
  console.error("[startup] App module failed to load", error);
  reportFrontendError({ phase: "startup", error });
  ReactDOM.createRoot(document.getElementById("root")!).render(<AppCrash error={error} phase="startup" />);
}

async function bootstrapScreenshotOverlay(): Promise<void> {
  // The overlay is never installed into renderer recovery (capture surfaces
  // only stop their session) and owns no recoverable tabs, so it skips the
  // recovery handshake and the main app modules entirely.
  const { ScreenshotOverlayRoot } = await import("./screenshotOverlayRoot");
  markOverlayStartup("app");
  ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <RootErrorBoundary>
        <ScreenshotOverlayRoot />
      </RootErrorBoundary>
    </React.StrictMode>,
  );
}

async function bootstrap(): Promise<void> {
  if (SCREENSHOT_OVERLAY_BOOT) return bootstrapScreenshotOverlay();
  const { getRecoveryBootstrap, markRecoveryStartup, trackRecoveryDescription } = await import("./lib/runtimeRecovery");
  const recovery = await getRecoveryBootstrap();
  markRecoveryStartup(recovery.recovering);
  if (recovery.recovering) {
    const { RecoveryWorkspace } = await import("./components/recovery/RecoveryWorkspace");
    ReactDOM.createRoot(document.getElementById("root")!).render(
      <React.StrictMode><RootErrorBoundary><RecoveryWorkspace bootstrap={recovery} /></RootErrorBoundary></React.StrictMode>,
    );
    return;
  }
  const { default: App } = await import("./App");
  const stopTracking = trackRecoveryDescription(recovery);
  if (import.meta.hot) import.meta.hot.dispose(stopTracking);

  ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <RootErrorBoundary>
        <App />
      </RootErrorBoundary>
    </React.StrictMode>,
  );
}

void bootstrap().catch(renderStartupCrash);
