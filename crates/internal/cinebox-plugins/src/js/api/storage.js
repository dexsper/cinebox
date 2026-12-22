import { native } from "cinebox:native";

/** The values the plugin keeps between its runs, as JSON and 5 MB at most. */
export const storage = {
  /** Returns `undefined` when nothing is stored under `key`. */
  async get(key) {
    const json = await native.storage.get(String(key));
    return json === undefined ? undefined : JSON.parse(json);
  },

  async set(key, value) {
    const json = JSON.stringify(value);

    if (json === undefined) throw new TypeError("only values that JSON can hold are stored");

    await native.storage.set(String(key), json);
  },

  async remove(key) {
    await native.storage.remove(String(key));
  },

  async keys() {
    return native.storage.keys();
  },
};
