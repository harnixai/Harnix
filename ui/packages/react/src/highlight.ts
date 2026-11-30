/**
 * Syntax highlighting for fenced code, loaded when a reply first has code in a language it knows.
 * Until the library arrives (or if it never does) code is drawn plain; the load tells whoever
 * subscribed, and they draw again. `highlight-lib.ts` holds the library and is only ever imported here.
 */

/** What a fence's language word names: the language, or its common spelling. */
const NAMES: Record<string, string> = {
  bash: "bash",
  sh: "bash",
  shell: "bash",
  zsh: "bash",
  console: "bash",
  css: "css",
  diff: "diff",
  patch: "diff",
  go: "go",
  golang: "go",
  ini: "ini",
  toml: "ini",
  js: "javascript",
  javascript: "javascript",
  jsx: "javascript",
  mjs: "javascript",
  json: "json",
  jsonc: "json",
  py: "python",
  python: "python",
  rs: "rust",
  rust: "rust",
  sql: "sql",
  ts: "typescript",
  typescript: "typescript",
  tsx: "typescript",
  html: "xml",
  xml: "xml",
  svg: "xml",
  yaml: "yaml",
  yml: "yaml",
};

/** Beyond this the highlighting costs more than it shows. */
const MAX_CHARS = 20_000;

let highlighter: ((language: string, code: string) => string) | null = null;
let loading = false;
let version = 0;
const listeners = new Set<() => void>();

/** The language the highlighter knows a fence's word as; undefined for one it does not know. */
export function highlightLanguage(word: string | undefined): string | undefined {
  return word ? NAMES[word.toLowerCase()] : undefined;
}

/** Changes when the highlighter arrives (a `useSyncExternalStore` snapshot). */
export function highlighterVersion(): number {
  return version;
}

export function subscribeHighlighter(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Start loading the highlighter, once. */
export function ensureHighlighter(): void {
  if (highlighter || loading) return;
  loading = true;
  import("./highlight-lib").then(
    (lib) => {
      highlighter = lib.highlight;
      version += 1;
      for (const listener of [...listeners]) listener();
    },
    () => {
      // Offline or blocked: code stays plain, and the next reply may try again.
      loading = false;
    },
  );
}

/** The code's HTML with its tokens marked; null while the highlighter is not here, or for a language it does not know. */
export function highlightCode(word: string | undefined, code: string): string | null {
  const language = highlightLanguage(word);
  if (!highlighter || !language || code.length > MAX_CHARS) return null;
  try {
    return highlighter(language, code);
  } catch {
    return null;
  }
}
