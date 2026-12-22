/** The language of the app, as a code like `en`. */
export let language = "en";

/** The settings of the plugin by name. The object stays the same when its values change. */
export const settings = {};

/** Takes `{ language, settings }` from the app, as JSON. */
export function configure(json) {
  const next = JSON.parse(json);
  language = next.language;

  for (const key of Object.keys(settings)) {
    delete settings[key];
  }

  Object.assign(settings, next.settings);
}
