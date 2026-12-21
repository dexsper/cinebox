package io.github.dexsper.cinebox.media;

import java.util.ArrayList;
import java.util.List;

/** Keeps each command as a line, such as {@code PAUSE} or {@code seek 1500}. */
final class RecordingCommands implements MediaCommandListener {
    final List<String> commands = new ArrayList<>();

    @Override
    public void onMediaCommand(MediaCommand command) {
        commands.add(command.name());
    }

    @Override
    public void onSeekTo(long positionMs) {
        commands.add("seek " + positionMs);
    }
}
