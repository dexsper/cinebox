-- `payload` is the card as JSON, as it is without its plugin: it has no `play`, and the hash of its poster instead of
-- the link. `given` is the card as the plugin gave it, when that is more. It may hold tokens and goes away with the
-- plugin, while the row stays.
CREATE TABLE card_mark (
    plugin TEXT NOT NULL,
    id TEXT NOT NULL,
    payload TEXT NOT NULL,
    given TEXT,
    status TEXT,
    is_liked INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (plugin, id)
);

CREATE TABLE watched_card (
    plugin TEXT NOT NULL,
    id TEXT NOT NULL,
    payload TEXT NOT NULL,
    given TEXT,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (plugin, id)
);

CREATE INDEX watched_card_updated ON watched_card (updated_at);

-- `address` is the SHA-256 of the url, which itself may hold a token. After `renew_at` the server is asked for a newer
-- picture.
-- `bytes` come last, so a change of the numbers before them does not write the whole picture again.
CREATE TABLE picture (
    plugin TEXT NOT NULL,
    address TEXT NOT NULL,
    size INTEGER NOT NULL,
    renew_at INTEGER NOT NULL,
    accessed_at INTEGER NOT NULL,
    bytes BLOB NOT NULL,
    PRIMARY KEY (plugin, address)
);

-- The limit sums the sizes on every write.
CREATE INDEX picture_accessed ON picture (accessed_at, size);
