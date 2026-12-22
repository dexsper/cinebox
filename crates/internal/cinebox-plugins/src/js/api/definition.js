/** What the plugin gave to `definePlugin`, `null` before that. */
export let definition = null;

/** Tells the app what the plugin offers. Returns `plugin`, and throws when called again. */
export function definePlugin(plugin) {
  if (definition !== null) throw new Error("definePlugin can be called only once");

  definition = plugin;

  return plugin;
}
