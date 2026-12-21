package io.github.dexsper.cinebox.text;

/**
 * Converts between Java's UTF-16 indexes and code point counts, which Rust
 * uses. An index out of the text is clamped to it.
 */
final class CodePoints {
    private CodePoints() {}

    static int toCharIndex(String text, int codePoints) {
        int total = text.codePointCount(0, text.length());
        int clamped = Math.max(0, Math.min(codePoints, total));
        return text.offsetByCodePoints(0, clamped);
    }

    static int toCodePointIndex(String text, int charIndex) {
        int clamped = Math.max(0, Math.min(charIndex, text.length()));
        return text.codePointCount(0, clamped);
    }
}
