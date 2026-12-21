package io.github.dexsper.cinebox.system;

import androidx.annotation.Nullable;

import java.util.Objects;

/**
 * Physical pixels of the window covered by system bars or a display cutout,
 * per edge, and by the on-screen keyboard at the bottom.
 */
public final class CoveredInsets {
    public final int left;
    public final int top;
    public final int right;
    public final int bottom;
    public final int keyboard;

    public CoveredInsets(int left, int top, int right, int bottom, int keyboard) {
        this.left = left;
        this.top = top;
        this.right = right;
        this.bottom = bottom;
        this.keyboard = keyboard;
    }

    @Override
    public boolean equals(@Nullable Object other) {
        if (!(other instanceof CoveredInsets)) {
            return false;
        }

        CoveredInsets insets = (CoveredInsets) other;
        boolean isSameEdges = left == insets.left
                && top == insets.top
                && right == insets.right
                && bottom == insets.bottom;
        return isSameEdges && keyboard == insets.keyboard;
    }

    @Override
    public int hashCode() {
        return Objects.hash(left, top, right, bottom, keyboard);
    }

    @Override
    public String toString() {
        return "CoveredInsets{" + left + ", " + top + ", " + right + ", " + bottom + ", keyboard " + keyboard + "}";
    }
}
