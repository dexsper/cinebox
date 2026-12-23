-- Both tables keep their rows when the plugin is removed.
CREATE TABLE file_position (
    plugin TEXT NOT NULL,
    source TEXT NOT NULL,
    card TEXT NOT NULL,
    file TEXT NOT NULL,
    time REAL NOT NULL,
    duration REAL NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (plugin, source, card, file)
);

CREATE TABLE playback_prefs (
    plugin TEXT NOT NULL,
    source TEXT NOT NULL,
    card TEXT NOT NULL,
    release TEXT NOT NULL,
    payload TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (plugin, source, card, release)
);
