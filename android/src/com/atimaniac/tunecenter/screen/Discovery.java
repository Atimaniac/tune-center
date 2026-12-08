package com.atimaniac.tunecenter.screen;

import org.json.JSONObject;

import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.SocketTimeoutException;
import java.util.ArrayList;
import java.util.List;

/**
 * Wyszukiwanie komputerów z Tune Center w sieci lokalnej: datagram
 * "TUNECENTER_DISCOVER" na adres rozgłoszeniowy i port serwera, odpowiedź
 * JSON {"app","name","port","version","api"}. Wołać poza wątkiem okna.
 */
final class Discovery {
    static final class Found {
        final String name;
        final String host;
        final int port;
        final String version;

        Found(String name, String host, int port, String version) {
            this.name = name;
            this.host = host;
            this.port = port;
            this.version = version;
        }
    }

    private Discovery() {}

    /** `broadcasts` - adresy rozgłoszeniowe (np. 192.168.1.255); zawsze też 255.255.255.255. */
    static List<Found> find(List<InetAddress> broadcasts, int port, int timeoutMs) throws Exception {
        List<Found> out = new ArrayList<Found>();
        DatagramSocket socket = new DatagramSocket();
        try {
            socket.setBroadcast(true);
            socket.setSoTimeout(250);
            byte[] ask = "TUNECENTER_DISCOVER".getBytes("UTF-8");
            List<InetAddress> targets = new ArrayList<InetAddress>(broadcasts);
            targets.add(InetAddress.getByName("255.255.255.255"));
            long end = System.currentTimeMillis() + timeoutMs;
            long nextSend = 0;
            byte[] buf = new byte[1024];
            while (System.currentTimeMillis() < end) {
                // Kilka prób: pierwszy datagram w Wi-Fi bywa gubiony.
                if (System.currentTimeMillis() >= nextSend) {
                    for (InetAddress t : targets) {
                        try {
                            socket.send(new DatagramPacket(ask, ask.length, t, port));
                        } catch (Exception e) {
                            // Adres niedostępny w tej sieci - następny.
                        }
                    }
                    nextSend = System.currentTimeMillis() + 600;
                }
                DatagramPacket reply = new DatagramPacket(buf, buf.length);
                try {
                    socket.receive(reply);
                } catch (SocketTimeoutException e) {
                    continue;
                }
                try {
                    JSONObject j = new JSONObject(new String(reply.getData(), 0, reply.getLength(), "UTF-8"));
                    if (!"Tune Center".equals(j.optString("app"))) {
                        continue;
                    }
                    String host = reply.getAddress().getHostAddress();
                    int p = j.optInt("port", port);
                    boolean known = false;
                    for (Found f : out) {
                        known |= f.host.equals(host) && f.port == p;
                    }
                    if (!known) {
                        out.add(new Found(j.optString("name", host), host, p, j.optString("version", "")));
                    }
                } catch (Exception e) {
                    // Nie ta odpowiedź.
                }
            }
        } finally {
            socket.close();
        }
        return out;
    }
}
