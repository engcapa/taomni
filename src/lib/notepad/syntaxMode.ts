export const syntaxModes = [
  ["auto", "自动识别", "Automatic"], ["plain", "纯文本", "Plain text"],
  ["cpp", "C / C++", "C / C++"], ["css", "CSS", "CSS"], ["go", "Go", "Go"],
  ["html", "HTML", "HTML"], ["java", "Java", "Java"], ["js", "JavaScript / JSX", "JavaScript / JSX"],
  ["json", "JSON", "JSON"], ["md", "Markdown", "Markdown"], ["php", "PHP", "PHP"],
  ["py", "Python", "Python"], ["rs", "Rust", "Rust"], ["sql", "SQL", "SQL"],
  ["ts", "TypeScript", "TypeScript"], ["tsx", "TSX", "TSX"], ["xml", "XML", "XML"], ["yaml", "YAML", "YAML"],
] as const;

export type NotepadSyntaxMode = (typeof syntaxModes)[number][0];

export function syntaxPath(path: string, mode: NotepadSyntaxMode = "auto") {
  if (mode === "auto") return path;
  return mode === "plain" ? null : mode;
}

const EXTENSION_LANGUAGE: Record<string, string> = {
  json: "JSON", jsonc: "JSON with Comments", yaml: "YAML", yml: "YAML", toml: "TOML", xml: "XML",
  ini: "INI", cfg: "INI", conf: "Properties", properties: "Properties", env: "Properties",
  md: "Markdown", markdown: "Markdown", mdown: "Markdown", html: "HTML", htm: "HTML", css: "CSS",
  js: "JavaScript", jsx: "JavaScript", ts: "TypeScript", tsx: "TSX", py: "Python", rs: "Rust",
  go: "Go", java: "Java", sql: "SQL", php: "PHP", c: "C / C++", cpp: "C / C++", h: "C / C++",
  sh: "Shell Script", csv: "CSV", tsv: "TSV", log: "Log",
};

/** Display language for a Notepad document: explicit syntax mode first, then extension. */
export function notepadLanguageLabel(path: string, mode: NotepadSyntaxMode = "auto"): string | null {
  if (mode === "plain") return "Plain Text";
  if (mode !== "auto") return syntaxModes.find(([id]) => id === mode)?.[2] ?? null;
  const name = path.split(/[\\/]/).pop() ?? "";
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return name.startsWith(".env") ? "Properties" : null;
  return EXTENSION_LANGUAGE[name.slice(dot + 1).toLowerCase()] ?? null;
}
