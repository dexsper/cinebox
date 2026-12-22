import { tmdb } from "cinebox";
import { VIDEOS } from "./catalog";
import { loadOwnVideos } from "./own-list";
import { describeLastStop } from "./progress";
import type { Video, VideoKind } from "./types";

const PAGE_SIZE = 4;
const DAY_SECONDS = 24 * 60 * 60;

interface VideoFilter {
  readonly kind?: VideoKind;
}

interface SectionOptions {
  /** Starts at 1. */
  readonly page: number;

  /** The chosen options by the id of the filter. */
  readonly filter?: VideoFilter;

  readonly signal: AbortSignal;
}

interface SearchOptions {
  readonly query: string;
  readonly page: number;
}

/** A tile of a section or of the search. One made with `tmdb` opens the page of the app. */
export interface Card {
  id?: string;
  title: string;
  note?: string;
  poster?: string;
  shape?: string;
}

/** What a section or a search tab shows at a time. */
export interface CardPage {
  items: Card[];

  hasMore?: boolean;

  /** In seconds. Until then the app shows the page again without asking the plugin. */
  maxAge?: number;
}

async function cardOf({ id, title, note, poster, tmdbId }: Video): Promise<Card> {
  const lastStop = await describeLastStop(id);
  const card = { id, title, note: lastStop ?? note, poster, shape: "wide" };

  return tmdbId === undefined ? card : tmdb.movie(tmdbId, card);
}

async function pageOf(videos: Video[], page: number): Promise<CardPage> {
  const end = page * PAGE_SIZE;
  const shown = videos.slice(end - PAGE_SIZE, end);

  return { items: await Promise.all(shown.map(cardOf)), hasMore: end < videos.length };
}

/** Returns a page of the videos of the plugin. */
export async function loadVideos({ page, filter }: SectionOptions): Promise<CardPage> {
  const kind = filter?.kind;

  if (kind === undefined) return pageOf(VIDEOS, page);

  const chosen = VIDEOS.filter((video) => video.kind === kind);
  return pageOf(chosen, page);
}

/** Returns the films TMDB knows. The app needs the title only when it cannot ask TMDB itself. */
export function loadFilms(): CardPage {
  const items = VIDEOS.flatMap(({ tmdbId, title }) => {
    return tmdbId === undefined ? [] : [tmdb.movie(tmdbId, { title })];
  });

  return { items, maxAge: DAY_SECONDS };
}

/** Returns a page of the videos from the user's own list. */
export async function loadOwnCards({ page, signal }: SectionOptions): Promise<CardPage> {
  return pageOf(await loadOwnVideos(signal), page);
}

/** Returns a page of the videos with `query` in the title. */
export async function findVideos({ query, page }: SearchOptions): Promise<CardPage> {
  const wanted = query.trim().toLowerCase();
  const found = VIDEOS.filter((video) => video.title.toLowerCase().includes(wanted));

  return pageOf(found, page);
}
