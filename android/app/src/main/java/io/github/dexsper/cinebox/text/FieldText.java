package io.github.dexsper.cinebox.text;

import androidx.annotation.Nullable;

import java.util.Objects;

/**
 * A field's text and selection as the Rust side holds them. {@code start} and
 * {@code end} count code points, which are Rust's characters; {@code start}
 * may come after {@code end} for a selection made backwards.
 */
public final class FieldText {
    public final String text;
    public final int start;
    public final int end;

    public FieldText(String text, int start, int end) {
        this.text = text;
        this.start = start;
        this.end = end;
    }

    @Override
    public boolean equals(@Nullable Object other) {
        if (!(other instanceof FieldText)) {
            return false;
        }

        FieldText field = (FieldText) other;
        return text.equals(field.text) && start == field.start && end == field.end;
    }

    @Override
    public int hashCode() {
        return Objects.hash(text, start, end);
    }

    @Override
    public String toString() {
        return "FieldText{" + text + ", " + start + ".." + end + "}";
    }
}
