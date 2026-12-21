package io.github.dexsper.cinebox.text;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import android.content.ClipboardManager;
import android.content.Context;
import android.os.SystemClock;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import java.util.ArrayList;
import java.util.List;

@RunWith(RobolectricTestRunner.class)
public class TextInputViewTest {
    private static final String EMOJI = "\uD83D\uDE00";

    private final Context context = ApplicationProvider.getApplicationContext();
    private final RecordingListener listener = new RecordingListener();
    private final TextInputView view = new TextInputView(context, listener);

    private static final class RecordingListener implements TextInputListener {
        final List<FieldText> edits = new ArrayList<>();
        int actions;
        int hidden;

        @Override
        public void onTextEdited(FieldText field) {
            edits.add(field);
        }

        @Override
        public void onEditorAction() {
            actions++;
        }

        @Override
        public void onKeyboardHidden() {
            hidden++;
        }
    }

    private InputConnection start(TextPurpose purpose, FieldText field) {
        view.start(purpose, TextAction.DONE, field);
        return view.onCreateInputConnection(new EditorInfo());
    }

    private static String textOf(InputConnection connection) {
        return connection.getExtractedText(new ExtractedTextRequest(), 0).text.toString();
    }

    private static KeyEvent key(int action, int keyCode) {
        long now = SystemClock.uptimeMillis();
        return new KeyEvent(now, now, action, keyCode, 0);
    }

    private FieldText lastEdit() {
        return listener.edits.get(listener.edits.size() - 1);
    }

    @Test
    public void shouldDescribeTheFieldToTheKeyboard() {
        view.start(TextPurpose.URL, TextAction.SEARCH, new FieldText("ab", 1, 2));
        EditorInfo info = new EditorInfo();
        view.onCreateInputConnection(info);

        assertEquals(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI, info.inputType);
        assertEquals(EditorInfo.IME_ACTION_SEARCH, info.imeOptions & EditorInfo.IME_MASK_ACTION);
        assertTrue((info.imeOptions & EditorInfo.IME_FLAG_NO_FULLSCREEN) != 0);
        assertEquals(1, info.initialSelStart);
        assertEquals(2, info.initialSelEnd);
    }

    @Test
    public void shouldBeAnEditorOnlyWhileTyping() {
        assertFalse(view.onCheckIsTextEditor());

        start(TextPurpose.TEXT, new FieldText("", 0, 0));
        assertTrue(view.onCheckIsTextEditor());

        view.stop();
        assertFalse(view.onCheckIsTextEditor());
    }

    @Test
    public void shouldReportTheWholeFieldAfterTyping() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("ab", 2, 2));

        connection.commitText("c", 1);

        assertEquals(new FieldText("abc", 3, 3), lastEdit());
    }

    @Test
    public void shouldCountTheSelectionInCodePoints() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText(EMOJI, 1, 1));

        connection.commitText("x", 1);

        assertEquals(new FieldText(EMOJI + "x", 2, 2), lastEdit());
    }

    @Test
    public void shouldReportOnlyOnceTheOutermostBatchEnds() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("", 0, 0));

        connection.beginBatchEdit();
        connection.commitText("a", 1);
        connection.commitText("b", 1);
        connection.endBatchEdit();

        assertEquals(1, listener.edits.size());
        assertEquals(new FieldText("ab", 2, 2), lastEdit());
    }

    @Test
    public void shouldNotReportAnEditThatChangesNothing() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("ab", 2, 2));

        connection.setSelection(2, 2);

        assertTrue(listener.edits.isEmpty());
    }

    @Test
    public void shouldDeleteOnBackspaceInsteadOfPassingItOn() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("ab", 2, 2));

        boolean isTaken = connection.sendKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DEL));
        connection.sendKeyEvent(key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_DEL));

        assertTrue(isTaken);
        assertEquals(1, listener.edits.size());
        assertEquals(new FieldText("a", 1, 1), lastEdit());
    }

    @Test
    public void shouldTakeBackspaceInAnEmptyField() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("", 0, 0));

        assertTrue(connection.sendKeyEvent(key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_DEL)));
        assertTrue(listener.edits.isEmpty());
    }

    @Test
    public void shouldCopyFromATextField() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("ab", 0, 0));

        assertTrue(connection.performContextMenuAction(android.R.id.selectAll));
        assertTrue(connection.performContextMenuAction(android.R.id.copy));

        ClipboardManager clipboard = context.getSystemService(ClipboardManager.class);
        assertEquals("ab", clipboard.getPrimaryClip().getItemAt(0).getText().toString());
    }

    @Test
    public void shouldKeepASecretOffTheClipboard() {
        InputConnection connection = start(TextPurpose.SECRET, new FieldText("pw", 0, 2));

        assertFalse(connection.performContextMenuAction(android.R.id.copy));
        assertFalse(connection.performContextMenuAction(android.R.id.cut));

        ClipboardManager clipboard = context.getSystemService(ClipboardManager.class);
        assertNull(clipboard.getPrimaryClip());
        assertEquals("pw", textOf(connection));
    }

    @Test
    public void shouldRefuseAMenuItemItHasNoCommandFor() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("ab", 0, 2));

        assertFalse(connection.performContextMenuAction(android.R.id.undo));
    }

    @Test
    public void shouldSendTheConfirmKey() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("ab", 2, 2));

        assertTrue(connection.performEditorAction(EditorInfo.IME_ACTION_DONE));
        assertEquals(1, listener.actions);
    }

    @Test
    public void shouldEndTypingOnBack() {
        start(TextPurpose.TEXT, new FieldText("ab", 2, 2));

        assertTrue(view.onKeyPreIme(KeyEvent.KEYCODE_BACK, key(KeyEvent.ACTION_DOWN, KeyEvent.KEYCODE_BACK)));
        assertEquals(0, listener.hidden);

        assertTrue(view.onKeyPreIme(KeyEvent.KEYCODE_BACK, key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK)));
        assertEquals(1, listener.hidden);
        assertFalse(view.onCheckIsTextEditor());
    }

    @Test
    public void shouldLeaveBackAloneWhenNotTyping() {
        assertFalse(view.onKeyPreIme(KeyEvent.KEYCODE_BACK, key(KeyEvent.ACTION_UP, KeyEvent.KEYCODE_BACK)));
        assertEquals(0, listener.hidden);
    }

    @Test
    public void shouldTakeRustsChangesWithoutReportingThemBack() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("ab", 2, 2));

        view.update(new FieldText("xyz", 3, 3));

        assertEquals("xyz", textOf(connection));
        assertTrue(listener.edits.isEmpty());
    }

    @Test
    public void shouldIgnoreRustsChangesOnceStopped() {
        InputConnection connection = start(TextPurpose.TEXT, new FieldText("ab", 2, 2));

        view.stop();
        view.update(new FieldText("xyz", 3, 3));

        assertEquals("ab", textOf(connection));
    }
}
