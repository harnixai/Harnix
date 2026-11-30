/**
 * 一个小的 markdown 渲染器：围栏代码、标题、列表、引用、分隔线、表格与常见行内格式。
 *
 * 移植自 旧界面 ui/runtime/markdown.js。刻意做小：不排公式、不透传 HTML；代码块带语言与复制，高亮由 `highlight.ts` 按需加载。
 * 加任何标记之前先把全部文本转义，所以模型输出 `<script>` 只会显示成文字——这是用
 * `dangerouslySetInnerHTML` 渲染它的前提。
 *
 * `untrusted`（扩展进程里的引擎的会话）：链接不成为 `<a>`，写成文字加看得见的网址，点了也不会去任何地方。
 */

export interface MarkdownOptions {
  /** 不受信的内容：链接画成不可点的文字与网址 */
  untrusted?: boolean;
  /** 代码块上"复制"按钮的字；不给就不画按钮（点击由画它的一方接，见 chat 的 `copyFromCode`） */
  copyLabel?: string;
  /** 复制之后按钮上的字；缺省同 copyLabel */
  copiedLabel?: string;
}

import { highlightCode, highlighterVersion } from "./highlight";

export function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

/** A top-level piece of the source: a fenced block, or a run of lines without a blank one. */
type Piece = { fence: true; lang: string; code: string } | { fence: false; text: string };

/** Pieces of the source, in order. A fence left open at the end (a reply still streaming) is a code block. */
function pieces(source: string): Piece[] {
  const lines = source.split("\n");
  const out: Piece[] = [];
  let run: string[] = [];
  const flush = () => {
    if (run.length) out.push({ fence: false, text: run.join("\n") });
    run = [];
  };
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i]!;
    const open = /^\s*```([^`]*)$/.exec(line);
    if (open) {
      flush();
      const word = open[1]!.trim().split(/\s+/)[0] ?? "";
      const code: string[] = [];
      for (i += 1; i < lines.length && !/^\s*```\s*$/.test(lines[i]!); i += 1) code.push(lines[i]!);
      out.push({ fence: true, lang: /^[\w+#.-]*$/.test(word) ? word : "", code: code.join("\n").replace(/\s+$/, "") });
    } else if (!line.trim()) flush();
    else run.push(line.replace(/\s+$/, ""));
  }
  flush();
  return out;
}

/**
 * The HTML of the source, one piece at a time: a piece already drawn (same text, same options, same
 * highlighter) is taken from the cache, so a reply streaming in parses only the piece it is still writing.
 */
const drawn = new Map<string, string>();
const DRAWN_MAX = 400;

export function markdown(source: string | null | undefined, options: MarkdownOptions = {}): string {
  const inline = options.untrusted ? inertInline : liveInline;
  const signature = `${options.untrusted ? "u" : "l"}\u0001${options.copyLabel ?? ""}\u0001${options.copiedLabel ?? ""}\u0001${highlighterVersion()}\u0001`;
  return pieces(String(source || ""))
    .map((piece) => {
      const key = piece.fence ? `${signature}F${piece.lang}\u0000${piece.code}` : `${signature}T${piece.text}`;
      let html = drawn.get(key);
      if (html === undefined) {
        html = piece.fence ? fenced(piece.lang, piece.code, options) : chunk(piece.text, inline);
        if (drawn.size >= DRAWN_MAX) drawn.clear();
        drawn.set(key, html);
      }
      return html;
    })
    .join("");
}

/** A code block: the language and (when asked for) a copy button over the code, which is highlighted if it can be. */
function fenced(lang: string, code: string, options: MarkdownOptions): string {
  const attr = lang ? ` data-lang="${escapeHtml(lang)}"` : "";
  const label = options.copyLabel ? escapeHtml(options.copyLabel) : "";
  // The words are drawn from attributes (CSS), not text, so a message's text is its own.
  const copy = label
    ? `<button type="button" class="hx-code-copy" data-copy data-label="${label}" data-label-done="${escapeHtml(options.copiedLabel ?? options.copyLabel!)}" aria-label="${label}" title="${label}"></button>`
    : "";
  const bar = lang || copy ? `<div class="hx-code-bar"${attr}>${copy}</div>` : "";
  const lit = highlightCode(lang, code);
  return `<div class="hx-code"${attr}>${bar}<pre><code${attr}${lit !== null ? ' class="hljs"' : ""}>${lit ?? escapeHtml(code)}</code></pre></div>`;
}

/** Lines with no blank one between them: a heading, list, quote, table, rule or paragraph. */
function chunk(text: string, inline: (text: string) => string): string {
  const out: string[] = [];
  let list: "ul" | "ol" | null = null;
  let paragraph: string[] = [];
  let table: { pendingHeader?: string[]; open?: boolean } | null = null;

  const flushParagraph = () => {
    if (!paragraph.length) return;
    out.push(`<p>${inline(paragraph.join(" "))}</p>`);
    paragraph = [];
  };
  const closeList = () => {
    if (!list) return;
    out.push(`</${list}>`);
    list = null;
  };
  const closeTable = () => {
    if (!table) return;
    // 一直没等到分隔行的表头只是普通文字，丢掉它等于悄悄吃掉模型的一行。
    if (table.pendingHeader) out.push(`<p>${inline(table.pendingHeader.join(" | "))}</p>`);
    else out.push("</tbody></table>");
    table = null;
  };
  const closeAll = () => {
    flushParagraph();
    closeList();
    closeTable();
  };

  for (const line of text.split("\n")) {
    const heading = /^(#{1,4})\s+(.*)$/.exec(line);
    if (heading) {
      closeAll();
      const level = heading[1]!.length;
      out.push(`<h${level}>${inline(heading[2]!)}</h${level}>`);
      continue;
    }

    if (/^(-{3,}|\*{3,}|_{3,})$/.test(line.trim())) {
      closeAll();
      out.push("<hr>");
      continue;
    }

    // 表格：表头行之后跟一条分隔行。
    if (line.includes("|") && !table) {
      const cells = splitRow(line);
      if (cells) {
        flushParagraph();
        table = { pendingHeader: cells };
        continue;
      }
    } else if (table && table.pendingHeader) {
      if (/^\s*\|?[\s:|-]+\|?\s*$/.test(line) && line.includes("-")) {
        closeList();
        out.push(
          `<table><thead><tr>${table.pendingHeader.map((c) => `<th>${inline(c)}</th>`).join("")}</tr></thead><tbody>`,
        );
        table = { open: true };
      } else {
        // 终究不是表格：表头行是普通文字。
        paragraph.push(table.pendingHeader.join(" | "));
        table = null;
        paragraph.push(line);
      }
      continue;
    } else if (table && table.open) {
      const cells = splitRow(line);
      if (cells) {
        out.push(`<tr>${cells.map((c) => `<td>${inline(c)}</td>`).join("")}</tr>`);
        continue;
      }
      closeTable();
    }

    if (/^\s*[-*+]\s+/.test(line)) {
      flushParagraph();
      closeTable();
      if (list !== "ul") {
        closeList();
        out.push("<ul>");
        list = "ul";
      }
      out.push(`<li>${inline(line.replace(/^\s*[-*+]\s+/, ""))}</li>`);
      continue;
    }

    const ordered = /^\s*\d+[.)]\s+(.*)$/.exec(line);
    if (ordered) {
      flushParagraph();
      closeTable();
      if (list !== "ol") {
        closeList();
        out.push("<ol>");
        list = "ol";
      }
      out.push(`<li>${inline(ordered[1]!)}</li>`);
      continue;
    }

    if (/^>\s?/.test(line)) {
      closeAll();
      out.push(`<blockquote>${inline(line.replace(/^>\s?/, ""))}</blockquote>`);
      continue;
    }

    closeList();
    paragraph.push(line);
  }

  closeAll();
  return out.join("");
}

function splitRow(line: string): string[] | null {
  const trimmed = line.trim();
  if (!trimmed.includes("|")) return null;
  const body = trimmed.replace(/^\|/, "").replace(/\|$/, "");
  const cells = body.split("|").map((c) => c.trim());
  return cells.length > 1 ? cells : null;
}

function formatted(text: string): string {
  return escapeHtml(text)
    .replace(/`([^`]+)`/g, (_, code: string) => `<code>${code}</code>`)
    .replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[\s(（])\*([^*\n]+)\*/g, "$1<em>$2</em>");
}

function liveInline(text: string): string {
  return formatted(text).replace(/\[([^\]]+)\]\((https?:[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noreferrer noopener">$1</a>');
}

/** 不受信：`[文字](网址)` 写成"文字 (网址)"，网址照原样看得见，没有 `<a>`。 */
function inertInline(text: string): string {
  return formatted(text).replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, '<span class="hx-inert-link">$1</span> (<code>$2</code>)');
}
