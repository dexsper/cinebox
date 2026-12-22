import { native } from "cinebox:native";

/** Returns the root element as `{ name, attributes, text, children }`. */
export function parseXml(text) {
  return JSON.parse(native.parseXml(String(text)));
}
