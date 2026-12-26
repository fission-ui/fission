package rs.fission.runtime;

import android.os.SystemClock;
import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.net.ConnectException;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.Callable;
import org.json.JSONArray;
import org.json.JSONObject;

/** Talk only to the loopback test-control server in this instrumentation target. */
final class LiveTest {
    private LiveTest() {}

    static void waitForStartup() throws Exception {
        waitUntil("startup", 60000, () -> {
            try {
                JSONObject node = node("mobile-smoke.startup.ready");
                if (node == null) return false;
                JSONObject bounds = node.optJSONObject("visible_bounds");
                return bounds != null && bounds.optDouble("width") > 0
                        && bounds.optDouble("height") > 0;
            } catch (ConnectException starting) {
                return false;
            }
        });
    }

    static void tap(String id) throws Exception {
        command("ScrollIntoView", id, "SelectorResolved");
        command("TapSelector", id, "Ok");
    }

    static void waitForField(String id, boolean focused, String value) throws Exception {
        waitUntil(id + ", focused=" + focused + ", value=" + value, 20000, () -> {
            JSONObject field = node(id);
            return field != null && field.optBoolean("text_editable")
                    && field.optBoolean("focused") == focused
                    && value.equals(field.isNull("value") ? "" : field.getString("value"));
        });
    }

    static void waitForCount(String count) throws Exception {
        waitUntil("counter=" + count, 20000, () -> {
            JSONArray items = command("GetText", null, "Text").getJSONArray("items");
            for (int i = 0; i < items.length(); ++i) {
                if (count.equals(items.getJSONObject(i).optString("text"))) return true;
            }
            return false;
        });
    }

    private static void waitUntil(String expected, long timeout, Callable<Boolean> check)
            throws Exception {
        long deadline = SystemClock.elapsedRealtime() + timeout;
        do {
            if (check.call()) return;
            SystemClock.sleep(120);
        } while (SystemClock.elapsedRealtime() < deadline);
        throw new AssertionError("Timed out waiting for " + expected);
    }

    private static JSONObject node(String id) throws Exception {
        JSONArray nodes = command("GetTree", null, "Tree").getJSONArray("nodes");
        for (int i = 0; i < nodes.length(); ++i) {
            JSONObject node = nodes.getJSONObject(i);
            if (id.equals(node.optString("identifier"))) return node;
        }
        return null;
    }

    private static JSONObject command(String command, String id, String expected) throws Exception {
        JSONObject body = new JSONObject().put("cmd", command);
        if (id != null) {
            JSONObject selector = new JSONObject().put("kind", "semantic_identifier")
                    .put("identifier", id);
            body.put("query", new JSONObject().put("selector", selector));
        }
        // The fixture returns a single compact JSON line and closes each connection.
        byte[] bytes = body.toString().getBytes(StandardCharsets.UTF_8);
        String header = "POST /cmd HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n"
                + "Connection: close\r\nContent-Length: " + bytes.length + "\r\n\r\n";
        try (Socket socket = new Socket("127.0.0.1", 48761)) {
            socket.setSoTimeout(10000);
            socket.getOutputStream().write(header.getBytes(StandardCharsets.US_ASCII));
            socket.getOutputStream().write(bytes);
            BufferedReader reader = new BufferedReader(new InputStreamReader(
                    socket.getInputStream(), StandardCharsets.UTF_8));
            String line;
            while ((line = reader.readLine()) != null && !line.isEmpty()) {}
            if (line == null) throw new IOException("Missing response to " + command);
            JSONObject response = new JSONObject(reader.readLine());
            if (!expected.equals(response.getString("status"))) {
                throw new AssertionError(command + " failed: " + response);
            }
            return response;
        }
    }
}
