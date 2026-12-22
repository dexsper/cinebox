class NeedsLogin extends Error {
  name = "NeedsLogin";
}

/** Returns an error that, when thrown, makes the app offer the settings of the plugin. */
export function needsLogin(message = "log in first") {
  return new NeedsLogin(message);
}
