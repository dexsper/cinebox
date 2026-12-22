const HEADER_NAME = /^[!#$%&'*+\-.^_`|~0-9a-z]+$/;
const LINE_BREAK = /[\r\n\0]/;

function normalizeName(name) {
  const text = String(name).toLowerCase();

  if (!HEADER_NAME.test(text)) throw new TypeError(`invalid header name ${JSON.stringify(text)}`);

  return text;
}

function normalizeValue(value) {
  const text = String(value).trim();

  if (LINE_BREAK.test(text)) throw new TypeError("a header value cannot have line breaks");

  return text;
}

/** The `Headers` of browsers. */
export class Headers {
  #values = new Map();

  constructor(init) {
    if (init === undefined || init === null) return;

    const pairs = typeof init[Symbol.iterator] === "function" ? init : Object.entries(init);

    for (const [name, value] of pairs) {
      this.append(name, value);
    }
  }

  append(name, value) {
    const key = normalizeName(name);
    this.#values.set(key, [...(this.#values.get(key) ?? []), normalizeValue(value)]);
  }

  delete(name) {
    this.#values.delete(normalizeName(name));
  }

  get(name) {
    return this.#values.get(normalizeName(name))?.join(", ") ?? null;
  }

  getSetCookie() {
    return [...(this.#values.get("set-cookie") ?? [])];
  }

  has(name) {
    return this.#values.has(normalizeName(name));
  }

  set(name, value) {
    this.#values.set(normalizeName(name), [normalizeValue(value)]);
  }

  forEach(callback, self) {
    for (const [name, value] of this) {
      callback.call(self, value, name, this);
    }
  }

  *entries() {
    const names = [...this.#values.keys()].toSorted();

    for (const name of names) {
      const values = this.#values.get(name);

      // Cookies may have commas of their own, so they are never joined.
      if (name === "set-cookie") {
        yield* values.map((value) => [name, value]);
        continue;
      }

      yield [name, values.join(", ")];
    }
  }

  *keys() {
    for (const [name] of this) {
      yield name;
    }
  }

  *values() {
    for (const [, value] of this) {
      yield value;
    }
  }

  [Symbol.iterator]() {
    return this.entries();
  }
}
