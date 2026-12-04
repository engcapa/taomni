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
