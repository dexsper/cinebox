package io.github.dexsper.cinebox.player;

import androidx.media3.common.PlaybackException;

import io.github.dexsper.cinebox.contract.Coded;

/** Why playback stopped, as far as the app tells the user. */
public enum PlaybackFailure implements Coded {
    NONE(0),
    /** The container or a codec cannot be played on this device. */
    UNSUPPORTED(1),
    /** The stream could not be read. */
    NETWORK(2),
    OTHER(3);

    private final int code;

    PlaybackFailure(int code) {
        this.code = code;
    }

    /** {@code errorCode} is one of {@code PlaybackException.ERROR_CODE_*}. */
    static PlaybackFailure of(int errorCode) {
        // ERROR_CODE_IO_* are the 2xxx range.
        if (errorCode / 1000 == 2) {
            return NETWORK;
        }

        switch (errorCode) {
            case PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED:
            case PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED:
            case PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES:
                return UNSUPPORTED;
            default:
                return OTHER;
        }
    }

    @Override
    public int code() {
        return code;
    }
}
