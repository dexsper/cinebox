package io.github.dexsper.cinebox.text;

import android.text.InputType;

import io.github.dexsper.cinebox.contract.Coded;
import io.github.dexsper.cinebox.contract.Codes;

import java.util.Set;

/** What a field holds, which decides the keyboard's layout and what it may do with the text. */
public enum TextPurpose implements Coded {
    TEXT(0, InputType.TYPE_CLASS_TEXT),
    URL(1, InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI),
    SECRET(2, InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD),
    // Keyboards honor this variation by turning off suggestions and autocorrect.
    VERBATIM(3, InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD);

    private final int code;
    private final int inputType;

    TextPurpose(int code, int inputType) {
        this.code = code;
        this.inputType = inputType;
    }

    /** A plain text field for a code this side does not know. */
    public static TextPurpose fromCode(int code) {
        return Codes.findOr(TextPurpose.class, code, TEXT);
    }

    @Override
    public int code() {
        return code;
    }

    int inputType() {
        return inputType;
    }

    /** A secret never reaches the clipboard. */
    Set<EditCommand> commands() {
        if (this == SECRET) {
            return EditCommand.SECRET;
        }

        return EditCommand.ALL;
    }
}
