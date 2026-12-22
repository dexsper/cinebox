CREATE TABLE storage (
    plugin TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    size INTEGER NOT NULL,
    PRIMARY KEY (plugin, key)
);

-- The quota sums the sizes of a plugin on every write.
CREATE INDEX storage_size ON storage (plugin, key, size);

CREATE TABLE last_source (
    title TEXT NOT NULL PRIMARY KEY,
    plugin TEXT NOT NULL,
    source TEXT NOT NULL
);
