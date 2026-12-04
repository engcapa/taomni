import type { Extension } from "@codemirror/state";
import { languageForPath as loadLanguage } from "../../lib/editor/languageForPath";

export function languageForPath(path: string | null | undefined): Promise<Extension | null> {
  return loadLanguage(path);
}
