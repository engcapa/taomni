import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../../lib/i18n";
import { externalPreviewHref } from "../../../lib/openFile/localHtmlBridge";

type Target = "internal" | "system";

export interface LocalHtmlLinkProvider {
  /** Only the transitional browser adapter supplies its legacy destination. */
  allowInternal?: boolean;
  getDefaultLinkTarget(): Target;
  openWebLink(request: {
    href: string;
    source: "browser-local";
    target: Target;
    requestId: string;
    isValid?: () => boolean;
  }): Promise<{ ok: true } | { ok: false; error: string; retryable: boolean }>;
}

interface Consent {
  href: string;
  requestId: string;
  defaultTarget: Target;
  target?: Target;
  busy: boolean;
  error?: string;
  retryable?: boolean;
}

const COOLDOWN_MS = 1000;

function gestureId(owner: string): string {
  // The native boundary accepts 128 bytes. A document owner may itself
  // be 128 bytes long and component-local counters repeat after remounts.
  const label = /^[a-zA-Z0-9_-]{1,64}$/.test(owner) ? owner : "preview";
  return `local-html-${label}-${crypto.randomUUID()}`;
}

/**
 * A frame can propose a URL, never consent. Freeze the destination and
 * target for the parent window. A route change under the same root is
 * also a new document, even if its resource token is unchanged.
 */
export function useLocalHtmlConsent(
  owner: string,
  token: string | undefined,
  src: string | undefined,
  visible: boolean,
  provider: LocalHtmlLinkProvider,
) {
  const t = useT();
  const [dialog, setDialog] = useState<Consent>();
  const pending = useRef<Consent | undefined>(undefined);
  const cooldown = useRef(0);
  const close = useCallback(() => {
    if (pending.current) cooldown.current = Date.now() + COOLDOWN_MS;
    pending.current = undefined;
    setDialog(undefined);
  }, []);

  useLayoutEffect(() => {
    close();
    return () => {
      if (pending.current) cooldown.current = Date.now() + COOLDOWN_MS;
      pending.current = undefined;
    };
  }, [owner, token, src, visible, close, provider.allowInternal]);

  const propose = useCallback((input: string) => {
    const href = externalPreviewHref(input);
    if (!href) return false;
    // A burst from an author script cannot replace the visible destination.
    if (!token || !src || !visible || document.hidden || pending.current || Date.now() < cooldown.current) return true;
    const request: Consent = {
      href, requestId: gestureId(owner),
      defaultTarget: provider.allowInternal ? provider.getDefaultLinkTarget() : "system",
      busy: false,
    };
    pending.current = request;
    setDialog(request);
    return true;
  }, [owner, token, src, visible, provider]);

  const confirm = useCallback(async (target: Target) => {
    if (!dialog || pending.current !== dialog || dialog.busy) return;
    if (!visible || document.hidden || !src || !token || (target === "internal" && !provider.allowInternal)) {
      close();
      return;
    }
    const attempt = { ...dialog, busy: true, error: undefined, target };
    pending.current = attempt;
    setDialog(attempt);
    const fail = (error: string, retryable: boolean) => {
      if (pending.current !== attempt) return;
      const next = { ...attempt, busy: false, error, retryable };
      pending.current = next;
      setDialog(next);
    };
    try {
      const result = await provider.openWebLink({
        href: attempt.href, source: "browser-local", target, requestId: attempt.requestId,
        isValid: () => pending.current === attempt && !document.hidden,
      });
      if (pending.current !== attempt) return;
      if (result.ok) close();
      else fail(result.error, result.retryable);
    } catch {
      fail(t("links.openFailed"), true);
    }
  }, [dialog, visible, src, token, close, provider, t]);

  return { dialog, propose, close, confirm };
}
