/// <reference types="vite/client" />

declare const __APP_VERSION__: string;

/** Automatic full-buffer observation: enabled in dev/QA, compiled out of production. */
declare const __TAOMNI_TERMINAL_TEXT_MIRROR__: boolean;

/**
 * ED-PARITY-002: true only in the isolated QA bundle (`vite build --mode qa`,
 * used by the qa-ui-auto `com.taomni.app.qa` binary). Normal builds compile the
 * save-race probe install branch away.
 */
declare const __TAOMNI_QA_SAVE_GATE__: boolean;
declare const __TAOMNI_QA_BROWSER__: boolean;
declare const __TAOMNI_BROWSER_FIXTURES__: boolean;
declare const __TAOMNI_QA_COMPLETION_OBSERVATION__: boolean;
declare const __TAOMNI_QA_UPDATER__: boolean;
declare const __TAOMNI_BUNDLED_VNC_VIEWER__: boolean;
declare const __TAOMNI_BUNDLED_RDP_VIEWER__: boolean;
declare const __TAOMNI_BUNDLED_MAIL_RENDERER__: boolean;
declare const __TAOMNI_BUNDLED_MFA_RENDERER__: boolean;
declare const __TAOMNI_BUNDLED_SOCKSCAP_RENDERER__: boolean;
declare const __TAOMNI_BUNDLED_SERVER_SETTINGS__: boolean;
declare const __TAOMNI_BUNDLED_SCREENSHOT_MEDIA__: boolean;
/** Screenshot overlay startup marks (`window.__TAOMNI_OVERLAY_TIMING__`): QA bundle only. */
declare const __TAOMNI_QA_OVERLAY_TIMING__: boolean;

/**
 * Issue #869: true only in the isolated QA bundle (`vite build --mode qa`) and
 * in the browser preview server. Installs the hidden approval probe chord used
 * by the multi-window QA cases; production builds compile it away.
 */
declare const __TAOMNI_QA_AGENT_APPROVAL_PROBE__: boolean;
