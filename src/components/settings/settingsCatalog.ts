// A searchable unit in the Settings panel. `id` doubles as the DOM anchor id
// (see SettingsAnchor in SettingsPanel.tsx). `titleKeys` are i18n keys whose
// resolved text is matched in the active locale, so search tracks whatever
// language the UI is showing. `terms` are extra literal aliases (kept bilingual
// where useful) for synonyms the visible labels don't contain.
//
// To make a newly-added settings panel searchable, add one entry here in the
// same order it renders and wrap its markup in <SettingsAnchor id="...">.
// Also place the entry id in the matching SETTINGS_GROUPS[].entryIds list.
export interface SettingsSearchEntry {
  id: string;
  titleKeys: string[];
  terms: string[];
}

// Collapsible group in the Settings panel. Order MUST match the render order
// in SettingsPanel. `titleKey` is the group header shown when collapsed.
export interface SettingsGroupDef {
  id: string;
  titleKey: string;
  entryIds: string[];
}


/** Build the exact active entry-to-group index. A missing or duplicate owner
 * is a programming error, not a reason to show a broken search/deep link. */
export function buildSettingsEntryIndex(
  entries: readonly SettingsSearchEntry[],
  groups: readonly SettingsGroupDef[],
): ReadonlyMap<string, string> {
  const expected = new Set<string>();
  for (const entry of entries) {
    if (expected.has(entry.id)) throw new Error(`Duplicate settings entry: ${entry.id}`);
    expected.add(entry.id);
  }
  const groupIds = new Set<string>();
  const map = new Map<string, string>();
  for (const group of groups) {
    if (groupIds.has(group.id)) throw new Error(`Duplicate settings group: ${group.id}`);
    groupIds.add(group.id);
    for (const entryId of group.entryIds) {
      if (!expected.has(entryId)) throw new Error(`Unknown settings entry: ${entryId}`);
      if (map.has(entryId)) throw new Error(`Multiple settings owners: ${entryId}`);
      map.set(entryId, group.id);
    }
  }
  for (const id of expected) {
    if (!map.has(id)) throw new Error(`Missing settings owner: ${id}`);
  }
  return map;
}

// Resolve only entries with a real owner in this build. Old online locations
// never redirect to the application proxy or another unrelated Core editor.
const RELOCATED_CORE_ANCHORS = new Map<string, string>([
  ["browser-links", "web-links"],
  ["browser-local-html", "file-open-local-html"],
]);

export function resolveSettingsAnchor(
  active: ReadonlyMap<string, string>,
  id: string,
): string | undefined {
  if (active.has(id)) return id;
  const relocated = RELOCATED_CORE_ANCHORS.get(id);
  return relocated && active.has(relocated) ? relocated : undefined;
}

const retiredOnlineEntries = new Set([
  "browser", "browser-search", "browser-identities", "browser-network",
  "browser-data", "browser-downloads", "browser-about",
]);

export function isRetiredBrowserSection(id: string) {
  return retiredOnlineEntries.has(id);
}

// Show a recovery action on an exact, otherwise empty search. A generic
// proxy search must still list only real application and module controls.
const retiredOnlineTerms = new Set([
  "browser settings", "browser proxy", "browser identities", "identity rules", "browser downloads",
  "browser engine", "search engine", "browsing data", "webrtc",
  "浏览器设置", "浏览器代理", "浏览器身份", "身份规则", "浏览器下载", "浏览器引擎", "搜索引擎", "浏览数据",
]);

export function isRetiredBrowserSearch(query: string) {
  return retiredOnlineTerms.has(query.trim().toLowerCase());
}
