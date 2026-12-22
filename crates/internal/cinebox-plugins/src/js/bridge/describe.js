import { definition } from "cinebox:api/definition";

const FUNCTION_MARK = "\0function";
const MAX_DEPTH = 12;

function describeValue(value, depth) {
  // The app looks for the same mark in the manifest.
  if (typeof value === "function") return FUNCTION_MARK;

  if (typeof value === "bigint" || typeof value === "symbol") return null;

  if (value === null || typeof value !== "object") return value;

  if (depth === MAX_DEPTH) throw new TypeError("the manifest is nested too deeply");

  if (Array.isArray(value)) return value.map((item) => describeValue(item, depth + 1));

  // Without a prototype, or a field named `__proto__` would vanish.
  const described = Object.create(null);

  for (const [name, field] of Object.entries(value)) {
    described[name] = describeValue(field, depth + 1);
  }

  return described;
}

/** Returns what the plugin gave to `definePlugin` as JSON, with a mark for each function. */
export function describe() {
  return JSON.stringify(describeValue(definition, 0));
}
