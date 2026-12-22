import { report } from "cinebox:web/console";
import { setTimeout } from "cinebox:web/timers";

const CONSTRUCTOR_KEY = Symbol("AbortSignal");

let abortSignal;

function callListener(signal, listener) {
  const event = { type: "abort", target: signal };

  if (typeof listener === "function") {
    listener.call(signal, event);
    return;
  }

  listener.handleEvent(event);
}

/** The `AbortSignal` of browsers. Its only event is `abort`. */
export class AbortSignal {
  #isAborted = false;
  #reason;
  #listeners = new Set();
  onabort = null;

  constructor(key) {
    if (key !== CONSTRUCTOR_KEY) throw new TypeError("use AbortController to get a signal");
  }

  static {
    // `AbortController` has to abort a signal, and plugins must not find a method for it.
    abortSignal = (signal, reason) => signal.#abort(reason);
  }

  static abort(reason) {
    const signal = new AbortSignal(CONSTRUCTOR_KEY);
    signal.#abort(reason);

    return signal;
  }

  static timeout(delay) {
    const signal = new AbortSignal(CONSTRUCTOR_KEY);
    setTimeout(() => signal.#abort(new DOMException("timed out", "TimeoutError")), delay);

    return signal;
  }

  static any(signals) {
    const all = [...signals];
    const signal = new AbortSignal(CONSTRUCTOR_KEY);
    const aborted = all.find((other) => other.aborted);

    if (aborted !== undefined) {
      signal.#abort(aborted.reason);
      return signal;
    }

    for (const other of all) {
      other.addEventListener("abort", () => signal.#abort(other.reason));
    }

    return signal;
  }

  #abort(reason) {
    if (this.#isAborted) return;

    this.#isAborted = true;
    this.#reason = reason === undefined ? new DOMException("aborted", "AbortError") : reason;

    const listeners = [...this.#listeners];
    this.#listeners.clear();

    if (typeof this.onabort === "function") listeners.unshift(this.onabort);

    for (const listener of listeners) {
      try {
        callListener(this, listener);
      } catch (error) {
        report(error);
      }
    }
  }

  get aborted() {
    return this.#isAborted;
  }

  get reason() {
    return this.#reason;
  }

  throwIfAborted() {
    if (this.#isAborted) throw this.#reason;
  }

  addEventListener(type, listener) {
    if (type === "abort" && listener && !this.#isAborted) this.#listeners.add(listener);
  }

  removeEventListener(type, listener) {
    if (type === "abort") this.#listeners.delete(listener);
  }
}

/** The `AbortController` of browsers. */
export class AbortController {
  #signal = new AbortSignal(CONSTRUCTOR_KEY);

  get signal() {
    return this.#signal;
  }

  abort(reason) {
    abortSignal(this.#signal, reason);
  }
}
