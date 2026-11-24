// `describe` — a plugin function the showcase's backend calls (`host.call-function`).
// `ctx.session` is the session it ran in, or null when it ran outside any.
async function describe(input, ctx) {
  return {
    tag: "showcase-fn-3c9e",
    received: input,
    session: ctx.session,
    via: ctx.via,
    function: ctx.function,
  };
}
