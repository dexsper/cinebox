package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;

import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

import java.util.Map;
import java.util.TreeMap;

import io.github.dexsper.cinebox.contract.JniContract;

@RunWith(RobolectricTestRunner.class)
public class RequestHeadersTest {
    @Test
    public void shouldParseHeadersAsTheContractSendsThem() throws Exception {
        JSONObject golden = JniContract.format("headers");

        Map<String, String> headers = RequestHeaders.parse(golden.getString("text"));

        assertEquals(JniContract.strings(golden.getJSONObject("parsed")), new TreeMap<>(headers));
    }

    @Test
    public void shouldTrimNamesAndValues() {
        Map<String, String> headers = RequestHeaders.parse(" Cookie :  a=1; b=2 ");

        assertEquals("a=1; b=2", headers.get("Cookie"));
    }

    @Test
    public void shouldKeepColonsInsideValues() {
        Map<String, String> headers = RequestHeaders.parse("Referer: https://example.com:8443/");

        assertEquals("https://example.com:8443/", headers.get("Referer"));
    }

    @Test
    public void shouldSkipLinesWithoutAName() {
        Map<String, String> headers = RequestHeaders.parse("\n: orphan\nno colon\nAccept: */*");

        assertEquals(Map.of("Accept", "*/*"), headers);
    }
}
