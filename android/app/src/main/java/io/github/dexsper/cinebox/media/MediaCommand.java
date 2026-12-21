package io.github.dexsper.cinebox.media;

import io.github.dexsper.cinebox.contract.Coded;

/** A transport control from outside the app: the remote, the "now playing" card, an assistant. */
public enum MediaCommand implements Coded {
    PLAY(0),
    PAUSE(1),
    PLAY_PAUSE(2),
    STOP(3),
    /** Carries a position: see {@link MediaCommandListener#onSeekTo}. */
    SEEK_TO(4),
    FAST_FORWARD(5),
    REWIND(6),
    NEXT(7),
    PREVIOUS(8);

    private final int code;

    MediaCommand(int code) {
        this.code = code;
    }

    @Override
    public int code() {
        return code;
    }
}
