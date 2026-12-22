function makeCard(kind, id, fallback) {
  if (!Number.isSafeInteger(id) || id <= 0) throw new TypeError(`${id} is not a TMDB id`);

  return { ...fallback, tmdb: { kind, id } };
}

/** The makers of cards of known titles. The app shows `fallback` when it cannot ask TMDB. */
export const tmdb = {
  movie: (id, fallback) => makeCard("movie", id, fallback),
  tv: (id, fallback) => makeCard("tv", id, fallback),
};
