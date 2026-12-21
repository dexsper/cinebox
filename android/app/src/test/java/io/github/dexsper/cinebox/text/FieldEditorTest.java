package io.github.dexsper.cinebox.text;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.text.Editable;
import android.text.Selection;
import android.text.SpannableStringBuilder;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

@RunWith(RobolectricTestRunner.class)
public class FieldEditorTest {
    private static final String EMOJI = "\uD83D\uDE00";

    private final Context context = ApplicationProvider.getApplicationContext();
    private final ClipboardManager clipboard = context.getSystemService(ClipboardManager.class);

    private Editable field(String text, int start, int end) {
        Editable editable = new SpannableStringBuilder(text);
        Selection.setSelection(editable, start, end);
        return editable;
    }

    private FieldEditor editor(Editable text) {
        return new FieldEditor(text, context);
    }

    private static String clipText(ClipboardManager clipboard) {
        ClipData clip = clipboard.getPrimaryClip();
        if (clip == null) {
            return null;
        }

        return clip.getItemAt(0).getText().toString();
    }

    @Test
    public void shouldDeleteTheWholeEmojiBeforeTheCaret() {
        Editable text = field("a" + EMOJI + "b", 3, 3);

        assertTrue(editor(text).deleteBackward());
        assertEquals("ab", text.toString());
        assertEquals(1, Selection.getSelectionStart(text));
    }

    @Test
    public void shouldDeleteTheWholeEmojiAfterTheCaret() {
        Editable text = field("a" + EMOJI + "b", 1, 1);

        assertTrue(editor(text).deleteForward());
        assertEquals("ab", text.toString());
    }

    @Test
    public void shouldDeleteASelectionMadeBackwards() {
        Editable text = field("abcd", 3, 1);

        assertTrue(editor(text).deleteBackward());
        assertEquals("ad", text.toString());
    }

    @Test
    public void shouldChangeNothingAtTheEdges() {
        Editable start = field("ab", 0, 0);
        Editable end = field("ab", 2, 2);

        assertFalse(editor(start).deleteBackward());
        assertFalse(editor(end).deleteForward());
        assertEquals("ab", start.toString());
        assertEquals("ab", end.toString());
    }

    @Test
    public void shouldSelectAll() {
        Editable text = field("abc", 1, 1);

        assertTrue(editor(text).selectAll());
        assertEquals(0, Selection.getSelectionStart(text));
        assertEquals(3, Selection.getSelectionEnd(text));
    }

    @Test
    public void shouldCopyTheSelection() {
        Editable text = field("abcd", 1, 3);

        assertTrue(editor(text).copy());
        assertEquals("bc", clipText(clipboard));
        assertEquals("abcd", text.toString());
    }

    @Test
    public void shouldCopyNothingWithoutASelection() {
        Editable text = field("abcd", 2, 2);

        assertFalse(editor(text).copy());
        assertNull(clipText(clipboard));
    }

    @Test
    public void shouldCutTheSelection() {
        Editable text = field("abcd", 1, 3);

        assertTrue(editor(text).cut());
        assertEquals("bc", clipText(clipboard));
        assertEquals("ad", text.toString());
    }

    @Test
    public void shouldPasteOverTheSelectionOnOneLine() {
        clipboard.setPrimaryClip(ClipData.newPlainText(null, "one\ntwo\r"));
        Editable text = field("abc", 1, 2);

        assertTrue(editor(text).paste());
        assertEquals("aone two c", text.toString());
        assertEquals(9, Selection.getSelectionStart(text));
        assertEquals(9, Selection.getSelectionEnd(text));
    }

    @Test
    public void shouldPasteNothingFromAnEmptyClipboard() {
        Editable text = field("abc", 1, 1);

        assertFalse(editor(text).paste());
        assertEquals("abc", text.toString());
    }
}
