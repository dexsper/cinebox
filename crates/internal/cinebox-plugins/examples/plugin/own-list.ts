import { needsLogin, settings } from "cinebox";
import { currentTexts } from "./texts";
import type { Video } from "./types";

/**
 * Returns the videos of the user: JSON with a list like `VIDEOS`, at the address from the settings.
 *
 * Asks for the settings when the address is not filled in or the server does not take the password.
 */
export async function loadOwnVideos(signal: AbortSignal): Promise<Video[]> {
  const { server, password } = settings;

  if (server === undefined) throw needsLogin(currentTexts().noAddress);

  const headers = new Headers();

  if (password !== undefined) headers.set("Authorization", `Bearer ${password}`);

  const response = await fetch(server, { headers, signal });

  if (response.status === 401) throw needsLogin(currentTexts().wrongPassword);

  if (!response.ok) throw new Error(`the server answered ${response.status}`);

  return response.json();
}
