import { native } from "cinebox:native";
import { onParamsChange, replaceParams, URLSearchParams } from "cinebox:web/search-params";

const EDITABLE_PARTS = [
  "protocol",
  "username",
  "password",
  "host",
  "hostname",
  "port",
  "pathname",
  "search",
  "hash",
];

function parseParts(url, base) {
  return native.parseUrl(String(url), base === undefined ? null : String(base));
}

/** The `URL` of browsers. */
export class URL {
  #parts;
  #params = new URLSearchParams();

  constructor(url, base) {
    const parts = parseParts(url, base);

    if (parts === null) throw new TypeError(`invalid URL: ${url}`);

    this.#adopt(parts);

    onParamsChange(this.#params, (query) => {
      this.#parts = native.changeUrl(this.#parts.href, "search", query) ?? this.#parts;
    });
  }

  static {
    for (const name of EDITABLE_PARTS) {
      Object.defineProperty(URL.prototype, name, {
        configurable: true,
        enumerable: true,
        get() {
          return this.#parts[name];
        },
        set(value) {
          const changed = native.changeUrl(this.#parts.href, name, String(value));

          // An impossible value leaves the url as it was, as in browsers.
          if (changed !== null) this.#adopt(changed);
        },
      });
    }
  }

  static canParse(url, base) {
    return parseParts(url, base) !== null;
  }

  static parse(url, base) {
    return URL.canParse(url, base) ? new URL(url, base) : null;
  }

  #adopt(parts) {
    this.#parts = parts;
    replaceParams(this.#params, parts.search);
  }

  get href() {
    return this.#parts.href;
  }

  set href(value) {
    const parts = parseParts(value);

    if (parts === null) throw new TypeError(`invalid URL: ${value}`);

    this.#adopt(parts);
  }

  get origin() {
    return this.#parts.origin;
  }

  get searchParams() {
    return this.#params;
  }

  toString() {
    return this.#parts.href;
  }

  toJSON() {
    return this.#parts.href;
  }
}
