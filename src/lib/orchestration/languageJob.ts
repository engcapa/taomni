import { fields } from "./workerOperation";

export const definition = "lsp.definition";
export const references = "lsp.references";
export const rename = "lsp.rename";
export const languageActions = [definition, references, rename] as const;
export type LanguageAction = typeof languageActions[number];
export const isLanguage = (value: unknown): value is LanguageAction =>
  value === definition || value === references || value === rename;

const names = {
  [definition]: "cpp-definition",
  [references]: "cpp-references",
  [rename]: "cpp-rename-preview",
};

export const languageRecipes = languageActions.map((action) => ({
  recipe: names[action], action, input: "/review/source.cpp", program: "/usr/lib/llvm-18/bin/clangd",
  args: ["--background-index=0", "--enable-config=0", "--clang-tidy=0", "--pch-storage=memory",
    "--limit-results=0", "--offset-encoding=utf-16", "--compile-commands-dir=/review", "--log=error", "-j=1"],
}));

export interface LanguageQuery {
  position: { line: number; character: number };
  identifier: string;
  replacement?: string;
  dryRun: boolean;
}

export const emptyToken = { line: "", column: "", identifier: "", replacement: "" };
export type TokenDraft = typeof emptyToken;

function name(word: unknown): word is string {
  return typeof word === "string" && /^[a-zA-Z][a-zA-Z0-9_]{0,63}$/.test(word)
    && !/(ghp_|github_pat_|^gh[ousr]_|^(AKIA|ASIA)[a-z0-9_]{8})/i.test(word);
}

export function validQuery(action: LanguageAction, query?: LanguageQuery): query is LanguageQuery {
  const editing = action === rename;
  return !!query && fields(query, editing ? 4 : 3) && fields(query.position, 2)
    && query.dryRun === editing && name(query.identifier)
    && Number.isInteger(query.position.line) && query.position.line >= 0 && query.position.line < 8192
    && Number.isInteger(query.position.character) && query.position.character >= 0
    && query.position.character + query.identifier.length <= 8192
    && (editing ? name(query.replacement) && query.replacement !== query.identifier : query.replacement === undefined);
}

export function languageQuery(action: LanguageAction, value: TokenDraft): LanguageQuery | undefined {
  if (![value.line, value.column].every((v) => /^[1-9]\d{0,3}$/.test(v))) return undefined;
  const query = {
    position: { line: Number(value.line) - 1, character: Number(value.column) - 1 },
    identifier: value.identifier, dryRun: action === rename,
    ...(action === rename ? { replacement: value.replacement } : {}),
  };
  return validQuery(action, query) ? query : undefined;
}

export function sameQuery(action: LanguageAction, expected: LanguageQuery, actual?: LanguageQuery) {
  return validQuery(action, actual) && actual.position.line === expected.position.line
    && actual.position.character === expected.position.character && expected.identifier === actual.identifier
    && expected.dryRun === actual.dryRun && expected.replacement === actual.replacement;
}
