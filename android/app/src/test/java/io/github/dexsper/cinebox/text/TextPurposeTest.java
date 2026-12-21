package io.github.dexsper.cinebox.text;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;

import org.junit.Test;

public class TextPurposeTest {
    @Test
    public void shouldReadAKnownCode() {
        assertEquals(TextPurpose.SECRET, TextPurpose.fromCode(2));
        assertEquals(TextAction.SEARCH, TextAction.fromCode(1));
    }

    @Test
    public void shouldFallBackToPlainTextForAnUnknownCode() {
        assertEquals(TextPurpose.TEXT, TextPurpose.fromCode(42));
        assertEquals(TextAction.DONE, TextAction.fromCode(42));
    }

    @Test
    public void shouldKeepSecretsOffTheClipboard() {
        assertFalse(TextPurpose.SECRET.commands().contains(EditCommand.COPY));
        assertFalse(TextPurpose.SECRET.commands().contains(EditCommand.CUT));
        assertTrue(TextPurpose.SECRET.commands().contains(EditCommand.PASTE));
    }

    @Test
    public void shouldAllowEveryCommandOutsideSecrets() {
        for (TextPurpose purpose : new TextPurpose[] {TextPurpose.TEXT, TextPurpose.URL, TextPurpose.VERBATIM}) {
            assertEquals(purpose.name(), EditCommand.ALL, purpose.commands());
        }
    }
}
