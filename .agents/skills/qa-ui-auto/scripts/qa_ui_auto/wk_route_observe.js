// qa-original-wk-route-review: read-only facts about the one isolated app dialog.
// Tokens are replaced only with the validated fixture origin, finite mode and
// recorded port. No address, configuration, source text or token is returned.
const requested = __ROUTE_MODE__, owned = __ROUTE_ORIGIN__, closed = __ROUTE_CLOSED_PORT__;
const openDialogs = [...document.querySelectorAll("dialog[open]")];
const reviews = openDialogs.filter(d => d.matches('[data-testid="browser-leave-dialog"]'));
const editors = openDialogs.filter(d => d.matches('[data-testid="browser-proxy-modal"]'));
const mode = document.querySelector('[data-testid="browser-proxy-mode"]');
if (!reviews.length) return {state: mode && !mode.disabled && mode.value === requested && !editors.length
  ? "settled-without-review" : "waiting"};
if (reviews.length !== 1) return {state: "ambiguous"};
const d = reviews[0], visible = e => !!e && e.isConnected && e.getClientRects().length > 0;
const one = (root, selector) => { const list = root.querySelectorAll(selector); return list.length === 1 ? list[0] : null; };
const meta = one(d, '[data-testid="browser-leave-meta"]'), label = one(d, '[data-testid="browser-leave-route-mode"]');
const source = one(d, '[data-testid="browser-leave-source"]'), button = one(d, '[data-testid="browser-leave-confirm"]');
const cancel = one(d, '[data-testid="browser-leave-cancel"]'), editor = editors.length === 1 ? editors[0] : null;
const host = editor && one(editor, '[data-testid="browser-proxy-host"]');
const port = editor && one(editor, '[data-testid="browser-proxy-port"]');
return {
  state: "shown",
  isolated: visible(d) && d.getAttribute("aria-modal") === "true" && meta?.dataset.intent === "switch" &&
    meta?.dataset.generic === "true" && openDialogs.every(x => x === d || x === editor),
  originalSource: visible(source) && source.textContent.trim() === owned,
  visibleDestination: visible(label) && label.dataset.mode === requested && !!label.textContent.trim(),
  ownerMatches: requested === "custom" ? !!editor && editors.length === 1 &&
    host?.value === "127.0.0.1" && port?.value === String(closed) : editors.length === 0,
  enabled: visible(button) && !button.disabled && visible(cancel) && !cancel.disabled &&
    button.dataset.presentation === meta?.dataset.presentation,
  oneView: meta?.dataset.reloadCount === "1" && visible(one(d, '[data-testid="browser-leave-reload-count"]')),
  presentation: meta?.dataset.presentation || null,
};
