import { fileExtension } from "../../openFile/classifyFile";

export interface JsonSyntaxDiagnostic {
  line: number;
  column: number;
  offset: number;
  message: string;
}

export interface JsonSyntaxAnalysis {
  revision: number;
  valid: boolean;
  diagnostic: JsonSyntaxDiagnostic | null;
}

export type JsonFormatResult =
  | { ok: true; revision: number; text: string; changed: boolean }
  | { ok: false; revision: number; error: string; line: number; column: number; offset: number };

export function isJsonConfigPath(path: string, syntaxMode?: string | null): boolean {
  if (syntaxMode && syntaxMode.toLowerCase() === "json") return true;
  const ext = fileExtension(path);
  return ext === "json" || ext === "jsonc";
}

export function isJsoncPath(path: string): boolean {
  return fileExtension(path) === "jsonc";
}

/**
 * Strip JSONC comments (`//` and `/* ... *\/`) and trailing commas while
 * preserving exact character/line positions using spaces and newlines so
 * parse diagnostics point at the true source line and column.
 */
export function stripJsoncPreservingOffsets(text: string): string {
  const out: string[] = [];
  let i = 0;
  const n = text.length;
  let inString = false;
  let escaped = false;

  while (i < n) {
    const ch = text[i];
    if (inString) {
      out.push(ch);
      if (escaped) {
        escaped = false;
      } else if (ch === "\\") {
        escaped = true;
      } else if (ch === "\"") {
        inString = false;
      }
      i += 1;
      continue;
    }

    if (ch === "\"") {
      inString = true;
      out.push(ch);
      i += 1;
      continue;
    }

    if (ch === "/" && i + 1 < n && text[i + 1] === "/") {
      out.push(" ", " ");
      i += 2;
      while (i < n && text[i] !== "\n" && text[i] !== "\r") {
        out.push(" ");
        i += 1;
      }
      continue;
    }

    if (ch === "/" && i + 1 < n && text[i + 1] === "*") {
      out.push(" ", " ");
      i += 2;
      while (i < n) {
        if (text[i] === "*" && i + 1 < n && text[i + 1] === "/") {
          out.push(" ", " ");
          i += 2;
          break;
        }
        out.push(text[i] === "\n" || text[i] === "\r" ? text[i] : " ");
        i += 1;
      }
      continue;
    }

    out.push(ch);
    i += 1;
  }

  // Strip trailing commas before `}` or `]` outside strings without shifting offsets.
  const chars = out;
  inString = false;
  escaped = false;
  for (let idx = 0; idx < chars.length; idx += 1) {
    const ch = chars[idx];
    if (inString) {
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === "\"") inString = false;
      continue;
    }
    if (ch === "\"") {
      inString = true;
      continue;
    }
    if (ch === ",") {
      let look = idx + 1;
      while (look < chars.length && /\s/.test(chars[look])) look += 1;
      if (look < chars.length && (chars[look] === "}" || chars[look] === "]")) {
        chars[idx] = " ";
      }
    }
  }
  return chars.join("");
}

function offsetToLineCol(text: string, offset: number): { line: number; column: number } {
  const clamped = Math.max(0, Math.min(offset, text.length));
  let line = 1;
  let lastBreak = -1;
  for (let i = 0; i < clamped; i += 1) {
    if (text[i] === "\n") {
      line += 1;
      lastBreak = i;
    }
  }
  return { line, column: clamped - lastBreak };
}

function lineColToOffset(text: string, line: number, column: number): number {
  let currentLine = 1;
  let i = 0;
  while (i < text.length && currentLine < line) {
    if (text[i] === "\n") currentLine += 1;
    i += 1;
  }
  return Math.max(0, Math.min(text.length, i + Math.max(0, column - 1)));
}

function extractDiagnosticFromError(text: string, error: unknown): JsonSyntaxDiagnostic {
  const message = error instanceof Error ? error.message : String(error);

  const lineColMatch = /line\s+(\d+)\s+column\s+(\d+)/i.exec(message);
  if (lineColMatch) {
    const line = Math.max(1, Number(lineColMatch[1]));
    const column = Math.max(1, Number(lineColMatch[2]));
    return { line, column, offset: lineColToOffset(text, line, column), message };
  }

  const posMatch = /position\s+(\d+)/i.exec(message);
  if (posMatch) {
    const offset = Math.max(0, Math.min(text.length, Number(posMatch[1])));
    const { line, column } = offsetToLineCol(text, offset);
    return { line, column, offset, message };
  }

  // Fallback: locate the first unexpected non-whitespace character or end of file.
  const trimmedEnd = text.trimEnd().length;
  const fallbackOffset = trimmedEnd > 0 ? Math.max(0, trimmedEnd - 1) : 0;
  const { line, column } = offsetToLineCol(text, fallbackOffset);
  return { line, column, offset: fallbackOffset, message };
}

/**
 * Pure local JSON/JSONC syntax check bound to `revision`.
 * Never accesses the network and never throws.
 */
export function analyzeJsonSyntax(
  text: string,
  revision: number,
  options?: { allowComments?: boolean },
): JsonSyntaxAnalysis {
  if (!text.trim()) {
    return {
      revision,
      valid: false,
      diagnostic: { line: 1, column: 1, offset: 0, message: "Empty JSON document" },
    };
  }
  const source = options?.allowComments ? stripJsoncPreservingOffsets(text) : text;
  try {
    JSON.parse(source);
    return { revision, valid: true, diagnostic: null };
  } catch (err) {
    return {
      revision,
      valid: false,
      diagnostic: extractDiagnosticFromError(text, err),
    };
  }
}

/**
 * Pure local JSON formatter bound to `revision`.
 * Preserves trailing newline if the input ended with one.
 */
export function formatJsonDocument(
  text: string,
  revision: number,
  options?: { indent?: number; allowComments?: boolean },
): JsonFormatResult {
  const indent = options?.indent ?? 2;
  const source = options?.allowComments ? stripJsoncPreservingOffsets(text) : text;
  try {
    const parsed = JSON.parse(source);
    const eol = text.includes("\r\n") ? "\r\n" : "\n";
    const hadTrailingNewline = /\r?\n$/.test(text);
    let formatted = JSON.stringify(parsed, null, indent);
    if (eol === "\r\n") formatted = formatted.replace(/\n/g, "\r\n");
    if (hadTrailingNewline) formatted += eol;
    return {
      ok: true,
      revision,
      text: formatted,
      changed: formatted !== text,
    };
  } catch (err) {
    const diag = extractDiagnosticFromError(text, err);
    return {
      ok: false,
      revision,
      error: diag.message,
      line: diag.line,
      column: diag.column,
      offset: diag.offset,
    };
  }
}
