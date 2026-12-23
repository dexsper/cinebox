package io.github.dexsper.cinebox.player;

import androidx.annotation.Nullable;
import androidx.media3.common.MimeTypes;

/** How a stream is delivered. The Rust side sends the names in lower case. */
enum StreamKind {
    UNKNOWN(null),
    HLS(MimeTypes.APPLICATION_M3U8),
    DASH(MimeTypes.APPLICATION_MPD),
    FILE(null);

    @Nullable
    private final String mimeType;

    StreamKind(@Nullable String mimeType) {
        this.mimeType = mimeType;
    }

    static StreamKind fromName(String name) {
        for (StreamKind kind : values()) {
            if (kind.name().equalsIgnoreCase(name)) {
                return kind;
            }
        }

        return UNKNOWN;
    }

    /** {@code null} leaves it to ExoPlayer, which goes by the url. */
    @Nullable
    String mimeType() {
        return mimeType;
    }
}
