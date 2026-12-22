import { native } from "cinebox:native";
import { bytesOf } from "cinebox:web/bytes";
import { Headers } from "cinebox:web/headers";

const CHARSET = /charset=["']?([^\s"';]+)/i;

/** The `Response` of browsers. Its body is there from the start, so it can be read many times. */
export class Response {
  #body;
  #headers;
  #init;

  constructor(body = null, init = {}) {
    this.#body = body === null ? new Uint8Array() : bytesOf(body);
    this.#headers = new Headers(init.headers);
    this.#init = { status: 200, statusText: "", url: "", redirected: false, ...init };
  }

  get status() {
    return this.#init.status;
  }

  get statusText() {
    return this.#init.statusText;
  }

  get ok() {
    return this.status >= 200 && this.status < 300;
  }

  get url() {
    return this.#init.url;
  }

  get redirected() {
    return this.#init.redirected;
  }

  get headers() {
    return this.#headers;
  }

  clone() {
    return new Response(this.#body.slice(), { ...this.#init, headers: this.#headers });
  }

  async bytes() {
    return this.#body.slice();
  }

  async arrayBuffer() {
    return this.#body.slice().buffer;
  }

  /** Unlike browsers, which read everything as UTF-8, follows the charset the server names. */
  async text() {
    const contentType = this.#headers.get("content-type") ?? "";
    const label = CHARSET.exec(contentType)?.[1] ?? "utf-8";
    const encoding = native.encodingName(label) ?? "utf-8";

    return native.decode(encoding, this.#body, { isStrict: false, isMarkKept: false });
  }

  async json() {
    return JSON.parse(await this.text());
  }
}
