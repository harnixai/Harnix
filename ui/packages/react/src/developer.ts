/** Developer mode: the devtools extension is on (`[dev] devtools = true`). What is the engine's own business — the injected-context rows, the request envelope — shows in a conversation only then. */
export function developerMode(extensions: readonly { id: string; enabled: boolean }[] | undefined): boolean {
  return Boolean(extensions?.some((e) => e.id === "devtools" && e.enabled));
}
