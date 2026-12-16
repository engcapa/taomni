/**
 * Built-in desktop browser translation resources (design §1/§3/§9).
 *
 * Owned by the browser UI. `shell-dev` spreads these objects into the main
 * dictionaries:
 *   - `browserEn` / `browserZhCN` at the root (new `browser`, `browserSettings`
 *     and `links`, `html` namespaces);
 *   - `browserMenuEn` / `browserMenuZhCN` inside the existing `menu` object;
 *   - `browserSidebarEn` / `browserSidebarZhCN` inside `sidebar`;
 *   - `browserSettingsGroupEn` / `browserSettingsGroupZhCN` inside `settings`;
 *   - `browserPlatformEn` / `browserPlatformZhCN` inside `platform`.
 *
 * The large English and Chinese dictionaries live in their own files so each
 * file stays within the source size budget.
 */
import { browserEn } from "./browserEnLocale";
import { browserZhCN } from "./browserZhCNLocale";
import type { BrowserLocaleShape } from "./browserEnLocale";

export type { BrowserLocaleShape };
export { browserEn, browserZhCN };

/** Keys merged into the existing `menu` namespace. */
export const browserMenuEn = {
  browser: "Browser",
};

export const browserMenuZhCN: typeof browserMenuEn = {
  browser: "浏览器",
};

/** Keys merged into the existing `sidebar` namespace. */
export const browserSidebarEn = {
  sideTabBrowser: "Browser",
};

export const browserSidebarZhCN: typeof browserSidebarEn = {
  sideTabBrowser: "浏览器",
};

/** Keys merged into the existing `settings` namespace. */
export const browserSettingsGroupEn = {
  groupBrowser: "Browser",
  browserTitle: "Browser",
};

export const browserSettingsGroupZhCN: typeof browserSettingsGroupEn = {
  groupBrowser: "浏览器",
  browserTitle: "浏览器",
};

/** Keys merged into the existing `platform` namespace. */
export const browserPlatformEn = {
  browser: "Browser",
};

export const browserPlatformZhCN: typeof browserPlatformEn = {
  browser: "浏览器",
};
