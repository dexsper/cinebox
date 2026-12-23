package io.github.dexsper.cinebox.player;

import androidx.annotation.Nullable;
import androidx.media3.common.MimeTypes;

/** A format of subtitle files, named like their extension. */
enum SubtitleFormat {
    VTT(MimeTypes.TEXT_VTT),
    SRT(MimeTypes.APPLICATION_SUBRIP),
    ASS(MimeTypes.TEXT_SSA),
    SSA(MimeTypes.TEXT_SSA),
    TTML(MimeTypes.APPLICATION_TTML);

    private final String mimeType;

    SubtitleFormat(String mimeType) {
        this.mimeType = mimeType;
    }

    /** {@code null} for a format the player does not read. */
    @Nullable
    static SubtitleFormat fromName(@Nullable String name) {
        for (SubtitleFormat format : values()) {
            if (format.name().equalsIgnoreCase(name)) {
                return format;
            }
        }

        return null;
    }

    String mimeType() {
        return mimeType;
    }
}
