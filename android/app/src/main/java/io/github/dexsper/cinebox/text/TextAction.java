package io.github.dexsper.cinebox.text;

import android.view.inputmethod.EditorInfo;

import io.github.dexsper.cinebox.contract.Coded;
import io.github.dexsper.cinebox.contract.Codes;

/** The keyboard's confirm key. */
public enum TextAction implements Coded {
    DONE(0, EditorInfo.IME_ACTION_DONE),
    SEARCH(1, EditorInfo.IME_ACTION_SEARCH);

    private final int code;
    private final int imeAction;

    TextAction(int code, int imeAction) {
        this.code = code;
        this.imeAction = imeAction;
    }

    /** Done for a code this side does not know. */
    public static TextAction fromCode(int code) {
        return Codes.findOr(TextAction.class, code, DONE);
    }

    @Override
    public int code() {
        return code;
    }

    int imeAction() {
        return imeAction;
    }
}
