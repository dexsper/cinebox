import { AbortController, AbortSignal } from "cinebox:web/abort";
import { console } from "cinebox:web/console";
import { TextDecoder, TextEncoder } from "cinebox:web/encoding";
import { fetch } from "cinebox:web/fetch";
import { Headers } from "cinebox:web/headers";
import { Response } from "cinebox:web/response";
import { URLSearchParams } from "cinebox:web/search-params";
import { queueMicrotask, setInterval, setTimeout, stopTimer } from "cinebox:web/timers";
import { URL } from "cinebox:web/url";

const GLOBALS = {
  AbortController,
  AbortSignal,
  Headers,
  Response,
  TextDecoder,
  TextEncoder,
  URL,
  URLSearchParams,
  clearInterval: stopTimer,
  clearTimeout: stopTimer,
  console,
  fetch,
  queueMicrotask,
  setInterval,
  setTimeout,
};

function defineGlobals() {
  for (const [name, value] of Object.entries(GLOBALS)) {
    Object.defineProperty(globalThis, name, {
      value,
      writable: true,
      configurable: true,
      enumerable: false,
    });
  }

  // Its callbacks run as jobs too, and an error in one would end the plugin.
  delete globalThis.FinalizationRegistry;
}

defineGlobals();
