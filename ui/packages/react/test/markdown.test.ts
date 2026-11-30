import { describe, expect, it, vi } from "vitest";
import { ensureHighlighter, highlighterVersion } from "../src/highlight";
import { markdown } from "../src/markdown";

describe("markdown", () => {
  it("先转义再加标记：模型输出的 HTML 只是文字", () => {
    const html = markdown('<script>alert(1)</script> **粗** `x<y`');
    expect(html).not.toContain("<script>");
    expect(html).toContain("&lt;script&gt;");
    expect(html).toContain("<strong>粗</strong>");
    expect(html).toContain("<code>x&lt;y</code>");
  });

  it("围栏代码原样保留，不被行内规则改写", () => {
    const html = markdown("前\n```js\nconst a = **b**;\n```\n后");
    expect(html).toBe('<p>前</p><div class="hx-code" data-lang="js"><div class="hx-code-bar" data-lang="js"></div><pre><code data-lang="js">const a = **b**;</code></pre></div><p>后</p>');
  });

  it("标题、列表、引用、表格、链接", () => {
    const html = markdown(
      "# 标题\n- a\n- b\n1. c\n> 引\n\n| h1 | h2 |\n|---|---|\n| x | y |\n\n[链](https://e.x/a)",
    );
    expect(html).toContain("<h1>标题</h1>");
    expect(html).toContain("<ul><li>a</li><li>b</li></ul><ol><li>c</li></ol>");
    expect(html).toContain("<blockquote>引</blockquote>");
    expect(html).toContain("<table><thead><tr><th>h1</th><th>h2</th></tr></thead><tbody><tr><td>x</td><td>y</td></tr></tbody></table>");
    expect(html).toContain('<a href="https://e.x/a" target="_blank" rel="noreferrer noopener">链</a>');
  });

  it("只有链接是 http(s) 时才成为链接", () => {
    expect(markdown("[x](javascript:alert(1))")).not.toContain("<a ");
  });

  it("没有分隔行的竖线行是普通文字", () => {
    expect(markdown("a | b\n下一行")).toBe("<p>a | b 下一行</p>");
  });

  it("代码块带语言标签；给了 copyLabel 才有复制按钮，字在属性里、不进正文", () => {
    const plain = markdown("```ts\nlet a = 1;\n```");
    expect(plain).toContain('class="hx-code-bar" data-lang="ts"');
    expect(plain).not.toContain("hx-code-copy");
    const html = markdown("```ts\nlet a = 1;\n```", { copyLabel: "Copy code", copiedLabel: "Copied" });
    expect(html).toContain('class="hx-code-copy" data-copy data-label="Copy code" data-label-done="Copied"');
    expect(new DOMParser().parseFromString(html, "text/html").body.textContent).toBe("let a = 1;");
    // No language and no button: no bar.
    expect(markdown("```\nx\n```")).toBe('<div class="hx-code"><pre><code>x</code></pre></div>');
  });

  it("流式中还没关上的围栏已经是代码块；围栏里的空行不拆块", () => {
    expect(markdown("说明\n\n```py\nprint(1)\n\nprint(2)")).toBe(
      '<p>说明</p><div class="hx-code" data-lang="py"><div class="hx-code-bar" data-lang="py"></div><pre><code data-lang="py">print(1)\n\nprint(2)</code></pre></div>',
    );
  });

  it("按块解析：一段话流进来时，前面的块与整段重解析的结果一样", () => {
    const whole = "# 标题\n\n- a\n- b\n\n一段 **粗** 字\n\n```js\nx\n```\n\n| h | i |\n|---|---|\n| 1 | 2 |";
    let streamed = "";
    for (const ch of whole) {
      streamed += ch;
      markdown(streamed);
    }
    expect(markdown(streamed)).toBe(markdown(whole));
    expect(markdown(whole)).toContain("<h1>标题</h1><ul><li>a</li><li>b</li></ul><p>一段 <strong>粗</strong> 字</p>");
  });

  it("高亮按需加载：到了之后已知语言的代码有 token，不认识的语言仍是原样", async () => {
    expect(markdown("```ts\nconst a = 1;\n```")).not.toContain("hljs-");
    ensureHighlighter();
    await vi.waitFor(() => expect(highlighterVersion()).toBeGreaterThan(0));
    const lit = markdown("```ts\nconst a = 1; // <x>\n```");
    expect(lit).toContain('<span class="hljs-keyword">const</span>');
    expect(lit).toContain("&lt;x&gt;");
    expect(lit).toContain('class="hljs"');
    expect(markdown("```nosuch\nconst a = 1;\n```")).not.toContain("hljs-");
    expect(markdown("```sh\necho $HOME\n```")).toContain("hljs");
  });
});
