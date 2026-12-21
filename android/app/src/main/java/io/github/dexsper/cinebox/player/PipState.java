package io.github.dexsper.cinebox.player;

import io.github.dexsper.cinebox.contract.Coded;

/** The floating video window (picture in picture). */
public enum PipState implements Coded {
    OFF(0),
    /** A video plays, and leaving the app moves it into the window. */
    READY(1),
    /** The app is drawn in the window. */
    SHOWN(2);

    private final int code;

    PipState(int code) {
        this.code = code;
    }

    @Override
    public int code() {
        return code;
    }
}
