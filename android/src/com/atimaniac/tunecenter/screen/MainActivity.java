package com.atimaniac.tunecenter.screen;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.view.View;
import android.view.WindowManager;

import org.json.JSONException;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/** Pulpit na pełnym ekranie; ekran nie gaśnie, dopóki aplikacja jest otwarta. */
public final class MainActivity extends Activity implements StreamClient.Listener, DashboardView.Listener {
    private DashboardView view;
    private Prefs prefs;
    private StreamClient client;
    private List<Metric> catalog = new ArrayList<Metric>();
    private int state = StreamClient.CONNECTING;
    private boolean gotValues;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        prefs = new Prefs(this);
        view = new DashboardView(this);
        view.setListener(this);
        setContentView(view);
    }

    @Override
    protected void onResume() {
        super.onResume();
        immersive();
        String cached = prefs.catalog();
        if (cached != null) {
            try {
                catalog = Metric.parseCatalog(cached);
            } catch (JSONException e) {
                catalog = new ArrayList<Metric>();
            }
        }
        gotValues = false;
        rebuild();
        List<String> sel = prefs.selected();
        client = new StreamClient("127.0.0.1", prefs.port(), sel == null ? new ArrayList<String>() : sel, prefs.hz(), this);
        client.start();
    }

    @Override
    protected void onPause() {
        super.onPause();
        if (client != null) {
            client.stop();
            client = null;
        }
    }

    @Override
    public void onWindowFocusChanged(boolean focus) {
        super.onWindowFocusChanged(focus);
        if (focus) {
            immersive();
        }
    }

    /** Pełny ekran bez pasków systemu (wracają po przeciągnięciu od krawędzi). */
    private void immersive() {
        getWindow().getDecorView().setSystemUiVisibility(
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                        | View.SYSTEM_UI_FLAG_FULLSCREEN
                        | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                        | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                        | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
    }

    /** Kafelki: wybrane odczyty w wybranej kolejności (albo domyślne). */
    private void rebuild() {
        Map<String, Metric> byId = new HashMap<String, Metric>();
        for (Metric m : catalog) {
            byId.put(m.id, m);
        }
        List<String> ids = prefs.selected();
        if (ids == null) {
            ids = Prefs.DEFAULT_IDS;
        }
        List<DashboardView.Tile> tiles = new ArrayList<DashboardView.Tile>();
        for (String id : ids) {
            Metric m = byId.get(id);
            if (m != null) {
                tiles.add(new DashboardView.Tile(m, prefs.threshold(m)));
            }
        }
        view.setTiles(tiles, prefs.columns());
        updateHint(tiles.isEmpty());
    }

    private void updateHint(boolean noTiles) {
        if (state != StreamClient.CONNECTED && !gotValues) {
            view.setHint(T.t(
                    "Brak połączenia z Tune Center (port " + prefs.port() + ").\n"
                            + "1. Na komputerze: Tune Center > TUNE > OSD > Drugi ekran - włącz \"Udostępniaj odczyty\" i \"Łącz tablety po USB\".\n"
                            + "2. Na tablecie włącz debugowanie USB i podłącz kabel.\n"
                            + "3. Zezwól na debugowanie w okienku na tablecie.\n"
                            + "Przytrzymaj palec na ekranie, aby otworzyć ustawienia.",
                    "No connection to Tune Center (port " + prefs.port() + ").\n"
                            + "1. On the computer: Tune Center > TUNE > OSD > Second screen - turn on \"Share readings\" and \"Connect tablets over USB\".\n"
                            + "2. On the tablet turn on USB debugging and plug in the cable.\n"
                            + "3. Allow debugging in the prompt on the tablet.\n"
                            + "Press and hold the screen to open the settings."));
        } else if (noTiles) {
            view.setHint(T.t(
                    "Nie wybrano żadnego odczytu. Przytrzymaj palec na ekranie, aby je wybrać.",
                    "No readings chosen. Press and hold the screen to choose them."));
        } else {
            view.setHint(null);
        }
    }

    @Override
    public void onSettings() {
        startActivity(new Intent(this, SettingsActivity.class));
    }

    // Zdarzenia strumienia (wątek klienta) przekazywane do wątku okna.

    @Override
    public void onCatalog(final String json) {
        final List<Metric> list;
        try {
            list = Metric.parseCatalog(json);
        } catch (JSONException e) {
            return;
        }
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                catalog = list;
                prefs.setCatalog(json);
                rebuild();
            }
        });
    }

    @Override
    public void onValues(String json) {
        final Map<String, Object> v;
        try {
            v = Metric.parseValues(json);
        } catch (JSONException e) {
            return;
        }
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                boolean first = !gotValues;
                gotValues = true;
                view.setValues(v);
                if (first) {
                    rebuild();
                }
            }
        });
    }

    @Override
    public void onState(final int s) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                state = s;
                view.setState(s);
                if (s == StreamClient.OFFLINE) {
                    // Stare wartości znikają - nie udają bieżących.
                    gotValues = false;
                    view.setValues(new HashMap<String, Object>());
                }
                rebuild();
            }
        });
    }
}
