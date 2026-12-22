import { native } from "cinebox:native";
import { bytesOf } from "cinebox:web/bytes";

/** The `TextEncoder` of browsers, without `encodeInto`. */
export class TextEncoder {
  get encoding() {
    return "utf-8";
  }

  encode(text = "") {
    return native.encode(String(text).toWellFormed());
  }
}

/** The `TextDecoder` of browsers. It decodes only whole texts. */
export class TextDecoder {
  #encoding;
  #isStrict;
  #isMarkKept;

  constructor(label = "utf-8", { fatal = false, ignoreBOM = false } = {}) {
    const encoding = native.encodingName(String(label));

    if (encoding === null) throw new RangeError(`unknown encoding ${label}`);

    this.#encoding = encoding;
    this.#isStrict = Boolean(fatal);
    this.#isMarkKept = Boolean(ignoreBOM);
  }

  get encoding() {
    return this.#encoding;
  }

  decode(data = new Uint8Array(), { stream = false } = {}) {
    if (stream) throw new TypeError("decoding in parts is not supported");

    const options = { isStrict: this.#isStrict, isMarkKept: this.#isMarkKept };
    return native.decode(this.#encoding, bytesOf(data), options);
  }
}
