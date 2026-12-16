import { defaultBrowserPreferences, type BrowserPreferences } from "../../../lib/ipc/browser";

export interface BrowserPreferencesChanged {
  links: boolean;
  search: boolean;
  network: boolean;
  localHtml: boolean;
  /** Number of settings sections that differ from the shipped defaults. */
  sections: number;
}

function sameValue(a: unknown, b: unknown): boolean {
  try {
    return JSON.stringify(a) === JSON.stringify(b);
  } catch {
    return false;
  }
}

/** Section-level "changed from default" markers (design §3.4). */
export function changedSections(preferences: BrowserPreferences): BrowserPreferencesChanged {
  const defaults = defaultBrowserPreferences();
  const links = preferences.linkTarget !== defaults.linkTarget;
  const search = preferences.searchTemplate !== defaults.searchTemplate;
  const network = preferences.network.mode !== defaults.network.mode
    || !sameValue(preferences.network.custom, defaults.network.custom);
  const localHtml = preferences.localHtml.scripts !== defaults.localHtml.scripts
    || preferences.localHtml.networkPolicy !== defaults.localHtml.networkPolicy
    || preferences.localHtml.network.mode !== defaults.localHtml.network.mode
    || !sameValue(preferences.localHtml.network.custom, defaults.localHtml.network.custom);
  const sections = [links, search, network, localHtml].filter(Boolean).length;
  return { links, search, network, localHtml, sections };
}

export const DEFAULT_BROWSER_PREFERENCES = defaultBrowserPreferences();
