// The greeter's Agent part, run by the engine in QuickJS: `main` is the `greet` command,
// `phrase` the function the greeter's backend calls. One table for both.

const GREETINGS = {
  en: (name) => `Hello, ${name}!`,
  zh: (name) => `你好，${name}！`,
};

const USAGE = "usage: greet en <name> | greet zh <name>";

// `greet <lang> <name…>`: argv is what follows the command's name.
async function main(argv, input, ctx) {
  const [lang, ...rest] = argv;
  if (!lang || lang === "help") return USAGE;
  const greet = GREETINGS[lang];
  if (!greet || rest.length === 0) throw new Error(USAGE);
  return `${greet(rest.join(" "))} (the greeter's plugin)`;
}

// `{name, lang?}` from the greeter's backend; `ctx.session` is the session it ran in.
async function phrase(input, ctx) {
  const lang = input && GREETINGS[input.lang] ? input.lang : "en";
  const name = (input && input.name) || "world";
  return { phrase: GREETINGS[lang](name), lang, session: ctx.session, via: ctx.via };
}
