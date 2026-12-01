/* Global options expected by the upstream distribution before it starts. */
window.urlParams = {
  offline: "1", stealth: "1", local: "1", splash: "0", plugins: "0",
  sync: "manual", gapi: "0", db: "0", od: "0", gh: "0", gl: "0", tr: "0",
  math: "0", ui: "kennedy", picker: "0", noSaveBtn: "1", noExitBtn: "1",
};
window.mxLoadResources = false;
window.mxLoadStylesheets = false;
window.mxLoadSettings = false;
window.mxLanguage = "en";
window.isLocalStorage = false;
window.mxIsElectron = false;
window.isSvgBrowser = true;
window.isMermaidEnabled = typeof structuredClone === "function";
window.DRAWIO_PUBLIC_BUILD = true;
window.DRAWIO_CONFIG = { enableCssDarkMode: true };
window.mxmeta = () => {};
// These libraries are in the signed document so downstream calls only need a completion.
window.mxscript = (src, onload, id, key, noWrite, onerror) => {
  if (/(?:^|\/)(?:extensions|stencils|shapes-14-6-5)\.min\.js$/.test(src)) queueMicrotask(() => onload?.());
  else queueMicrotask(() => onerror?.("Resource unavailable offline"));
};
window.mxinclude = window.mxscript;
