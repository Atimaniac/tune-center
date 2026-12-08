package com.atimaniac.tunecenter.screen;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URL;
import java.net.URLEncoder;
import java.util.List;

/**
 * Strumień odczytów z Tune Center (Server-Sent Events, GET /api/v1/stream).
 * Działa w osobnym wątku i sam łączy się ponownie co 2 s (np. po wyjęciu
 * kabla). Zdarzenia przychodzą w wątku klienta.
 */
final class StreamClient {
    static final int CONNECTING = 0;
    static final int CONNECTED = 1;
    static final int OFFLINE = 2;
    /** Tune Center odrzucił kod dostępu. */
    static final int UNAUTHORIZED = 3;

    interface Listener {
        void onCatalog(String json);

        void onValues(String json);

        void onState(int state);
    }

    private final String url;
    private final Listener listener;
    private volatile boolean running;
    private volatile HttpURLConnection conn;
    private Thread thread;

    /** `ids` puste - wszystkie odczyty; `key` pusty - bez kodu (USB). */
    StreamClient(String host, int port, String key, List<String> ids, int hz, Listener listener) {
        StringBuilder u = new StringBuilder("http://").append(host).append(':').append(port).append("/api/v1/stream?hz=").append(hz);
        if (!key.isEmpty()) {
            u.append("&key=").append(key.replaceAll("[^0-9A-Za-z]", ""));
        }
        if (!ids.isEmpty()) {
            StringBuilder joined = new StringBuilder();
            for (String id : ids) {
                if (joined.length() > 0) {
                    joined.append(',');
                }
                joined.append(id);
            }
            try {
                u.append("&ids=").append(URLEncoder.encode(joined.toString(), "UTF-8"));
            } catch (java.io.UnsupportedEncodingException e) {
                throw new RuntimeException(e);
            }
        }
        this.url = u.toString();
        this.listener = listener;
    }

    String url() {
        return url;
    }

    void start() {
        running = true;
        thread = new Thread(new Runnable() {
            @Override
            public void run() {
                loop();
            }
        }, "tc-stream");
        thread.start();
    }

    void stop() {
        running = false;
        HttpURLConnection c = conn;
        if (c != null) {
            c.disconnect();
        }
        if (thread != null) {
            thread.interrupt();
        }
    }

    private void loop() {
        while (running) {
            listener.onState(CONNECTING);
            boolean refused = false;
            try {
                read();
            } catch (Unauthorized e) {
                refused = true;
            } catch (Exception e) {
                // Brak serwera, Wi-Fi albo kabla, przekroczony czas - ponowna próba.
            }
            if (!running) {
                break;
            }
            listener.onState(refused ? UNAUTHORIZED : OFFLINE);
            try {
                Thread.sleep(2000);
            } catch (InterruptedException e) {
                break;
            }
        }
    }

    private void read() throws Exception {
        HttpURLConnection c = (HttpURLConnection) new URL(url).openConnection();
        conn = c;
        c.setConnectTimeout(3000);
        // Serwer wysyła wartości co najmniej raz na sekundę; dłuższa cisza
        // to zerwane połączenie.
        c.setReadTimeout(5000);
        c.setRequestProperty("Accept", "text/event-stream");
        c.setUseCaches(false);
        try {
            if (c.getResponseCode() == 401) {
                throw new Unauthorized();
            }
            if (c.getResponseCode() != 200) {
                throw new java.io.IOException("HTTP " + c.getResponseCode());
            }
            BufferedReader in = new BufferedReader(new InputStreamReader(c.getInputStream(), "UTF-8"));
            String event = "message";
            StringBuilder data = new StringBuilder();
            boolean connected = false;
            String line;
            while (running && (line = in.readLine()) != null) {
                if (line.isEmpty()) {
                    if (data.length() > 0) {
                        if (!connected) {
                            connected = true;
                            listener.onState(CONNECTED);
                        }
                        dispatch(event, data.toString());
                    }
                    event = "message";
                    data.setLength(0);
                } else if (line.startsWith("event:")) {
                    event = line.substring(6).trim();
                } else if (line.startsWith("data:")) {
                    if (data.length() > 0) {
                        data.append('\n');
                    }
                    data.append(line.substring(5).trim());
                }
            }
        } finally {
            c.disconnect();
            conn = null;
        }
    }

    private static final class Unauthorized extends Exception {}

    private void dispatch(String event, String data) {
        if ("metrics".equals(event)) {
            listener.onCatalog(data);
        } else if ("values".equals(event)) {
            listener.onValues(data);
        }
    }
}
