package io.github.dexsper.cinebox.contract;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.IOException;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.Iterator;
import java.util.Map;
import java.util.TreeMap;

/**
 * android/jni-contract.json, which the Rust side is tested against too. Its
 * path comes from Gradle; org.json needs Robolectric's runner.
 */
public final class JniContract {
    private static final String PATH_PROPERTY = "cinebox.jniContract";

    private JniContract() {}

    public static JSONObject load() {
        String path = System.getProperty(PATH_PROPERTY);
        if (path == null) {
            throw new IllegalStateException(PATH_PROPERTY + " is not set; run the tests through Gradle");
        }

        try {
            byte[] bytes = Files.readAllBytes(Paths.get(path));
            return new JSONObject(new String(bytes, StandardCharsets.UTF_8));
        } catch (IOException | JSONException error) {
            throw new IllegalStateException("cannot read the JNI contract at " + path, error);
        }
    }

    /** One of the text formats, such as {@code tracks}. */
    public static JSONObject format(String name) throws JSONException {
        return load().getJSONObject("formats").getJSONObject(name);
    }

    /** The string values of a JSON object, sorted by key. */
    public static Map<String, String> strings(JSONObject entries) throws JSONException {
        Map<String, String> values = new TreeMap<>();
        Iterator<String> keys = entries.keys();
        while (keys.hasNext()) {
            String key = keys.next();
            values.put(key, entries.getString(key));
        }

        return values;
    }

    /** The JNI descriptor of {@code method}, such as {@code (ILjava/lang/String;)V}. */
    public static String descriptor(Method method) {
        StringBuilder descriptor = new StringBuilder("(");
        for (Class<?> parameter : method.getParameterTypes()) {
            descriptor.append(descriptor(parameter));
        }

        return descriptor.append(')').append(descriptor(method.getReturnType())).toString();
    }

    private static String descriptor(Class<?> type) {
        if (type.isArray()) {
            return "[" + descriptor(type.getComponentType());
        }

        if (!type.isPrimitive()) {
            return "L" + type.getName().replace('.', '/') + ";";
        }

        if (type == void.class) {
            return "V";
        }

        if (type == boolean.class) {
            return "Z";
        }

        if (type == byte.class) {
            return "B";
        }

        if (type == char.class) {
            return "C";
        }

        if (type == short.class) {
            return "S";
        }

        if (type == int.class) {
            return "I";
        }

        if (type == long.class) {
            return "J";
        }

        if (type == float.class) {
            return "F";
        }

        return "D";
    }
}
