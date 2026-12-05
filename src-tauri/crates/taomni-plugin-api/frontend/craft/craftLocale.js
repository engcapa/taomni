// Use the same commands as the editor's language settings. Changing the
// language leaves the engine, open document, undo history and draft intact.
export function craftLanguages(preferences) {
  const codes = new Set();
  for (const preference of preferences.split(",")) {
    const tag = preference.trim().replaceAll("_", "-").toLowerCase();
    if (!tag) continue;
    if (/^zh(?:-|$)/.test(tag)) {
      codes.add(/(?:^|-)(?:hant|tw|hk|mo)(?:-|$)/.test(tag) ? "zh-hant" : "zh-hans");
    } else {
      codes.add(tag);
      codes.add(tag.split("-")[0]);
    }
  }
  codes.add("en");
  return [...codes];
}

export async function applyCraftLanguage(app, api, preferences) {
  for (const code of craftLanguages(preferences)) {
    try {
      if (app === "wordcraft") await api.execute("ui.language", { value: code });
      else if (app === "gridcraft") await api.execute("app.language.set", { language: code });
      else if (app === "pdfcraft") await api.request("ui.set", { key: "language", value: code });
      else await api.execute("app.language", { language: code });
      document.documentElement.lang = code;
      return;
    } catch (error) {
      if (!/language/i.test(String(error)) || code === "en") throw error;
    }
  }
}
