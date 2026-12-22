import { native } from "cinebox:native";

const LEADING_QUESTION_MARK = /^\?/;

const pairsOf = new WeakMap();
const listenerOf = new WeakMap();

function parseQuery(query) {
  return native.parseQuery(query.replace(LEADING_QUESTION_MARK, ""));
}

function readPairs(init) {
  if (init === null || typeof init !== "object") return parseQuery(String(init));

  const entries = typeof init[Symbol.iterator] === "function" ? [...init] : Object.entries(init);
  return entries.map(([name, value]) => [String(name), String(value)]);
}

function compareNames([left], [right]) {
  if (left < right) return -1;

  if (left > right) return 1;

  return 0;
}

/** The `URLSearchParams` of browsers. */
export class URLSearchParams {
  constructor(init = "") {
    pairsOf.set(this, readPairs(init));
  }

  #change(pairs) {
    pairsOf.set(this, pairs);
    listenerOf.get(this)?.(this.toString());
  }

  get size() {
    return pairsOf.get(this).length;
  }

  append(name, value) {
    this.#change([...pairsOf.get(this), [String(name), String(value)]]);
  }

  delete(name) {
    this.#change(pairsOf.get(this).filter(([key]) => key !== String(name)));
  }

  get(name) {
    const pair = pairsOf.get(this).find(([key]) => key === String(name));
    return pair?.[1] ?? null;
  }

  getAll(name) {
    const pairs = pairsOf.get(this).filter(([key]) => key === String(name));
    return pairs.map(([, value]) => value);
  }

  has(name) {
    return pairsOf.get(this).some(([key]) => key === String(name));
  }

  set(name, value) {
    const key = String(name);
    const pairs = pairsOf.get(this);
    const first = pairs.findIndex(([other]) => other === key);

    if (first < 0) {
      this.append(key, value);
      return;
    }

    const kept = pairs.filter(([other], index) => other !== key || index === first);
    this.#change(kept.with(first, [key, String(value)]));
  }

  sort() {
    this.#change(pairsOf.get(this).toSorted(compareNames));
  }

  forEach(callback, self) {
    for (const [name, value] of this) {
      callback.call(self, value, name, this);
    }
  }

  entries() {
    const copies = pairsOf.get(this).map((pair) => [...pair]);
    return copies.values();
  }

  keys() {
    const names = pairsOf.get(this).map(([name]) => name);
    return names.values();
  }

  values() {
    const values = pairsOf.get(this).map(([, value]) => value);
    return values.values();
  }

  [Symbol.iterator]() {
    return this.entries();
  }

  toString() {
    return native.formatQuery(pairsOf.get(this));
  }
}

/** Calls `listener` with the whole query whenever a method of `params` changes it. */
export function onParamsChange(params, listener) {
  listenerOf.set(params, listener);
}

/** Replaces everything in `params` with `query`. The listener is not called. */
export function replaceParams(params, query) {
  pairsOf.set(params, parseQuery(query));
}
