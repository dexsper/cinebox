package io.github.dexsper.cinebox.player;

import java.util.HashMap;
import java.util.Map;

/** The HTTP headers the Rust side sends with a stream (player.rs `load`). */
final class RequestHeaders {
    private RequestHeaders() {}

    /**
     * {@code lines} holds {@code Name: value} lines joined with newlines.
     * Names and values are trimmed; a line without a name is skipped.
     */
    static Map<String, String> parse(String lines) {
        Map<String, String> headers = new HashMap<>();
        for (String line : lines.split("\n")) {
            int colon = line.indexOf(':');
            if (colon <= 0) {
                continue;
            }

            String name = line.substring(0, colon).trim();
            String value = line.substring(colon + 1).trim();
            headers.put(name, value);
        }

        return headers;
    }
}
