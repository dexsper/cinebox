package io.github.dexsper.cinebox.system;

import android.view.View;

import androidx.annotation.Nullable;

import io.github.dexsper.cinebox.contract.Coded;
import io.github.dexsper.cinebox.contract.Codes;

/** An interface sound: a press, or focus moving one way. */
public enum UiSound implements Coded {
    ACTIVATE(0, View.NO_ID),
    UP(1, View.FOCUS_UP),
    DOWN(2, View.FOCUS_DOWN),
    LEFT(3, View.FOCUS_LEFT),
    RIGHT(4, View.FOCUS_RIGHT);

    private final int code;
    private final int focusDirection;

    UiSound(int code, int focusDirection) {
        this.code = code;
        this.focusDirection = focusDirection;
    }

    /** {@code null} for a code this side does not know. */
    @Nullable
    public static UiSound fromCode(int code) {
        return Codes.find(UiSound.class, code);
    }

    @Override
    public int code() {
        return code;
    }

    /** One of {@code View.FOCUS_*}; {@link View#NO_ID} for {@link #ACTIVATE}. */
    int focusDirection() {
        return focusDirection;
    }
}
