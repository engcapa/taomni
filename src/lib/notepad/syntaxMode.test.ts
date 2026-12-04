import { EditorState } from "@codemirror/state";
import { language } from "@codemirror/language";
import { expect, it } from "vitest";
import { languageForPath } from "../editor/languageForPath";
import { syntaxModes, syntaxPath } from "./syntaxMode";

it.each(syntaxModes.filter(([id]) => id !== "plain" && id !== "auto"))("loads the shared grammar for %s", async (mode) => {
  const support = await languageForPath(syntaxPath("notes.txt", mode));
  expect(support).toBeTruthy();
  const state = EditorState.create({ extensions: support!.language });
  expect(state.facet(language)).toBe(support!.language);
});

it("detects source paths, leaves unknown files plain, and can disable a recognized grammar", async () => {
  const ts = await languageForPath(syntaxPath("C:\\work\\source.TS"));
  expect(ts).toBe(await languageForPath("file.mts"));
  expect(await languageForPath(syntaxPath("notes.txt"))).toBeNull();
  expect(await languageForPath(syntaxPath("file.ts", "plain"))).toBeNull();
});
