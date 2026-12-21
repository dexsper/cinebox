package io.github.dexsper.cinebox.text;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;

import android.view.KeyEvent;

import org.junit.Test;

public class EditCommandTest {
    @Test
    public void shouldMapTheKeyboardsMenuItems() {
        assertEquals(EditCommand.SELECT_ALL, EditCommand.forMenuItem(android.R.id.selectAll));
        assertEquals(EditCommand.CUT, EditCommand.forMenuItem(android.R.id.cut));
        assertEquals(EditCommand.COPY, EditCommand.forMenuItem(android.R.id.copy));
        assertEquals(EditCommand.PASTE, EditCommand.forMenuItem(android.R.id.paste));
        assertEquals(EditCommand.PASTE, EditCommand.forMenuItem(android.R.id.pasteAsPlainText));
    }

    @Test
    public void shouldMapTheDeleteKeys() {
        assertEquals(EditCommand.DELETE_BACKWARD, EditCommand.forKey(KeyEvent.KEYCODE_DEL));
        assertEquals(EditCommand.DELETE_FORWARD, EditCommand.forKey(KeyEvent.KEYCODE_FORWARD_DEL));
    }

    @Test
    public void shouldLeaveOtherKeysAndItemsToTheApp() {
        assertNull(EditCommand.forKey(KeyEvent.KEYCODE_ENTER));
        assertNull(EditCommand.forMenuItem(android.R.id.undo));
    }
}
