package io.github.dexsper.cinebox.text;

import static org.junit.Assert.assertEquals;

import org.junit.Test;

public class CodePointsTest {
    /** An emoji outside the BMP is one code point and two chars. */
    private static final String TEXT = "a\uD83D\uDE00b";

    @Test
    public void shouldCountAnEmojiAsTwoChars() {
        assertEquals(3, CodePoints.toCharIndex(TEXT, 2));
    }

    @Test
    public void shouldCountAnEmojiAsOneCodePoint() {
        assertEquals(2, CodePoints.toCodePointIndex(TEXT, 3));
    }

    @Test
    public void shouldClampCodePointsToTheText() {
        assertEquals(0, CodePoints.toCharIndex(TEXT, -1));
        assertEquals(4, CodePoints.toCharIndex(TEXT, Integer.MAX_VALUE));
    }

    @Test
    public void shouldClampCharsToTheText() {
        assertEquals(0, CodePoints.toCodePointIndex(TEXT, -1));
        assertEquals(3, CodePoints.toCodePointIndex(TEXT, 99));
    }
}
