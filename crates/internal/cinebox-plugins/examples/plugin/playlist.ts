import type { Quality } from "./types";

const VARIANT_HEIGHT = /^#EXT-X-STREAM-INF:.*RESOLUTION=\d+x(\d+)/;

/** Returns the qualities an HLS playlist offers, the best one first. */
export async function readQualities(playlistUrl: string, signal: AbortSignal): Promise<Quality[]> {
  const response = await fetch(playlistUrl, { signal });

  if (!response.ok) throw new Error(`the server answered ${response.status}`);

  const text = await response.text();
  const lines = text.split("\n");
  const qualities: Quality[] = [];

  for (const [index, line] of lines.entries()) {
    const height = VARIANT_HEIGHT.exec(line)?.[1];

    if (height === undefined) continue;

    // The line after a variant is its address, usually a relative one.
    const { href } = new URL(lines[index + 1], playlistUrl);
    qualities.push({ id: height, title: `${height}p`, url: href });
  }

  return qualities.toSorted((left, right) => Number(right.id) - Number(left.id));
}
