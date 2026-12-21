package io.github.dexsper.cinebox.contract;

import androidx.annotation.Nullable;

/** Looks up {@link Coded} constants by the number the Rust side sent. */
public final class Codes {
    private Codes() {}

    /** The constant of {@code type} known by {@code code}, or {@code null} for a code this side does not know. */
    @Nullable
    public static <E extends Enum<E> & Coded> E find(Class<E> type, int code) {
        for (E constant : type.getEnumConstants()) {
            if (constant.code() == code) {
                return constant;
            }
        }

        return null;
    }

    /** Like {@link #find}, with {@code fallback} for a code this side does not know. */
    public static <E extends Enum<E> & Coded> E findOr(Class<E> type, int code, E fallback) {
        E found = find(type, code);
        if (found == null) {
            return fallback;
        }

        return found;
    }
}
