package com.atimaniac.tunecenter.screen;

import android.content.Context;
import android.content.SharedPreferences;

import org.json.JSONArray;
import org.json.JSONException;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

/** Ustawienia aplikacji zapisane na tablecie. */
final class Prefs {
    static final int DEFAULT_PORT = 47800;

    /** Odczyty pokazywane, dopóki użytkownik nic nie wybierze. */
    static final List<String> DEFAULT_IDS = Arrays.asList(
            "fps.avg", "fps.low1", "gpu.temp", "gpu.usage", "gpu.power", "cpu.temp", "cpu.power", "game.dlss", "game.reflex");

    private final SharedPreferences p;

    Prefs(Context c) {
        p = c.getSharedPreferences("tunecenter", Context.MODE_PRIVATE);
    }

    /** Adres komputera z Tune Center; pusto - jeszcze nie wybrano. */
    String host() {
        return p.getString("host", "");
    }

    void setHost(String host) {
        p.edit().putString("host", host.trim()).apply();
    }

    /** Kod dostępu z Tune Center (połączenie przez Wi-Fi). */
    String key() {
        return p.getString("key", "");
    }

    void setKey(String key) {
        p.edit().putString("key", key.trim()).apply();
    }

    /** Nazwa wybranego komputera (do pokazania). */
    String computer() {
        return p.getString("computer", "");
    }

    void setComputer(String name) {
        p.edit().putString("computer", name).apply();
    }

    int port() {
        return p.getInt("port", DEFAULT_PORT);
    }

    void setPort(int port) {
        p.edit().putInt("port", port).apply();
    }

    /** Odświeżanie: ile razy na sekundę (1-10). */
    int hz() {
        return p.getInt("hz", 2);
    }

    void setHz(int hz) {
        p.edit().putInt("hz", hz).apply();
    }

    /** Liczba kolumn; 0 - dobierana sama. */
    int columns() {
        return p.getInt("columns", 0);
    }

    void setColumns(int columns) {
        p.edit().putInt("columns", columns).apply();
    }

    boolean startOnPower() {
        return p.getBoolean("start_on_power", false);
    }

    void setStartOnPower(boolean on) {
        p.edit().putBoolean("start_on_power", on).apply();
    }

    /** Wybrane odczyty w kolejności kafelków; `null` - jeszcze nie wybrano. */
    List<String> selected() {
        String s = p.getString("selected", null);
        if (s == null) {
            return null;
        }
        List<String> out = new ArrayList<String>();
        try {
            JSONArray a = new JSONArray(s);
            for (int i = 0; i < a.length(); i++) {
                out.add(a.getString(i));
            }
        } catch (JSONException e) {
            return null;
        }
        return out;
    }

    void setSelected(List<String> ids) {
        p.edit().putString("selected", new JSONArray(ids).toString()).apply();
    }

    /** Progi odczytu: zapisane, domyślne albo `null` (bez kolorów). */
    Threshold threshold(Metric m) {
        String s = p.getString("thr." + m.id, null);
        if ("off".equals(s)) {
            return null;
        }
        Threshold t = Threshold.decode(s);
        return t != null ? t : Threshold.defaults(m);
    }

    /** `null` - bez kolorów. */
    void setThreshold(String id, Threshold t) {
        p.edit().putString("thr." + id, t == null ? "off" : t.encode()).apply();
    }

    void resetThreshold(String id) {
        p.edit().remove("thr." + id).apply();
    }

    /** Ostatni katalog z Tune Center (do wyboru odczytów bez połączenia). */
    String catalog() {
        return p.getString("catalog", null);
    }

    void setCatalog(String json) {
        p.edit().putString("catalog", json).apply();
    }
}
