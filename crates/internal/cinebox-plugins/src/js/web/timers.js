import { native } from "cinebox:native";
import { report } from "cinebox:web/console";

const MAX_TIMERS = 1_000;
const MIN_INTERVAL_MS = 4;
const MAX_DELAY_MS = 0x7fff_ffff;

const timers = new Map();
let lastId = 0;

function wait(id, delayMs) {
  native.sleep(id, delayMs).then(() => fire(id));
}

function fire(id) {
  const timer = timers.get(id);

  if (timer === undefined) return;

  if (timer.isRepeating) {
    wait(id, timer.delayMs);
  } else {
    timers.delete(id);
  }

  try {
    timer.callback(...timer.values);
  } catch (error) {
    report(error);
  }
}

function requireFunction(callback) {
  if (typeof callback !== "function") throw new TypeError("the callback must be a function");
}

function startTimer(callback, { delay, isRepeating, values }) {
  requireFunction(callback);

  if (timers.size >= MAX_TIMERS) throw new RangeError("too many timers");

  const shortestMs = isRepeating ? MIN_INTERVAL_MS : 0;
  const wholeMs = Math.trunc(Number(delay)) || 0;
  const delayMs = Math.min(Math.max(wholeMs, shortestMs), MAX_DELAY_MS);

  lastId += 1;
  timers.set(lastId, { callback, delayMs, isRepeating, values });
  wait(lastId, delayMs);

  return lastId;
}

/** Calls `callback` once after `delay` milliseconds. Returns the number that stops the timer. */
export function setTimeout(callback, delay, ...values) {
  return startTimer(callback, { delay, isRepeating: false, values });
}

/** Calls `callback` every `delay` milliseconds. Returns the number that stops the timer. */
export function setInterval(callback, delay, ...values) {
  return startTimer(callback, { delay, isRepeating: true, values });
}

/** Stops a timer of either kind. Does nothing when there is none with this number. */
export function stopTimer(id) {
  if (timers.delete(id)) native.cancel(id);
}

/** Calls `callback` when the code that runs now is done. */
export function queueMicrotask(callback) {
  requireFunction(callback);

  // An error thrown straight out of a queued job would end the plugin.
  const job = Promise.resolve().then(() => callback());
  job.catch(report);
}
