package com.atimaniac.tunecenter.screen;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.DialogInterface;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Bundle;
import android.text.InputType;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.CheckBox;
import android.widget.CompoundButton;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONException;

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URL;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Ustawienia: połączenie, wybór odczytów z katalogu Tune Center, ich
 * kolejność i progi kolorów. Wszystko zapisywane od razu.
 */
public final class SettingsActivity extends Activity {
    private static final int[] HZ = {1, 2, 4, 10};

    private Prefs prefs;
    private LinearLayout root;
    private List<Metric> catalog = new ArrayList<Metric>();
    private List<String> selected;

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        prefs = new Prefs(this);
        String cached = prefs.catalog();
        if (cached != null) {
            try {
                catalog = Metric.parseCatalog(cached);
            } catch (JSONException e) {
                catalog = new ArrayList<Metric>();
            }
        }
        selected = prefs.selected();
        if (selected == null) {
            selected = new ArrayList<String>();
            for (String id : Prefs.DEFAULT_IDS) {
                if (find(id) != null) {
                    selected.add(id);
                }
            }
        }
        ScrollView scroll = new ScrollView(this);
        root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        int pad = px(16);
        root.setPadding(pad, pad, pad, pad);
        scroll.addView(root);
        setContentView(scroll);
        build();
        if (catalog.isEmpty()) {
            fetch();
        }
    }

    private int px(int dp) {
        return Math.round(dp * getResources().getDisplayMetrics().density);
    }

    private Metric find(String id) {
        for (Metric m : catalog) {
            if (m.id.equals(id)) {
                return m;
            }
        }
        return null;
    }

    private void save() {
        prefs.setSelected(selected);
    }

    /** Buduje cały ekran od nowa (po każdej zmianie listy). */
    private void build() {
        root.removeAllViews();
        heading(T.t("Połączenie", "Connection"));

        LinearLayout row = line();
        row.addView(label(T.t("Port Tune Center:", "Tune Center port:")));
        final EditText port = new EditText(this);
        port.setInputType(InputType.TYPE_CLASS_NUMBER);
        port.setText(String.valueOf(prefs.port()));
        port.setMinEms(4);
        port.setOnFocusChangeListener(new View.OnFocusChangeListener() {
            @Override
            public void onFocusChange(View v, boolean focus) {
                if (!focus) {
                    savePort(port);
                }
            }
        });
        row.addView(port);
        root.addView(row);

        row = line();
        row.addView(label(T.t("Odświeżanie:", "Refresh:")));
        String[] hzNames = new String[HZ.length];
        int hzAt = 1;
        for (int i = 0; i < HZ.length; i++) {
            hzNames[i] = T.t(HZ[i] + " na sekundę", HZ[i] + " per second");
            if (HZ[i] == prefs.hz()) {
                hzAt = i;
            }
        }
        row.addView(spinner(hzNames, hzAt, new Chosen() {
            @Override
            public void chosen(int i) {
                prefs.setHz(HZ[i]);
            }
        }));
        root.addView(row);

        row = line();
        row.addView(label(T.t("Kolumny:", "Columns:")));
        String[] cols = new String[7];
        cols[0] = T.t("dobierane same", "automatic");
        for (int i = 1; i < cols.length; i++) {
            cols[i] = String.valueOf(i);
        }
        row.addView(spinner(cols, Math.min(prefs.columns(), 6), new Chosen() {
            @Override
            public void chosen(int i) {
                prefs.setColumns(i);
            }
        }));
        root.addView(row);

        CheckBox power = new CheckBox(this);
        power.setText(T.t("Otwieraj po podłączeniu kabla (Android 9 i starsze)", "Open when the cable is plugged in (Android 9 and older)"));
        power.setChecked(prefs.startOnPower());
        power.setOnCheckedChangeListener(new CompoundButton.OnCheckedChangeListener() {
            @Override
            public void onCheckedChanged(CompoundButton b, boolean on) {
                prefs.setStartOnPower(on);
            }
        });
        root.addView(power);

        Button refresh = new Button(this);
        refresh.setText(T.t("Pobierz listę odczytów z Tune Center", "Get the reading list from Tune Center"));
        refresh.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                savePort(port);
                fetch();
            }
        });
        root.addView(refresh);

        if (catalog.isEmpty()) {
            root.addView(note(T.t(
                    "Lista odczytów pojawi się po pierwszym połączeniu z Tune Center.",
                    "The reading list appears after the first connection to Tune Center.")));
            return;
        }

        heading(T.t("Na ekranie (kolejność kafelków)", "On screen (tile order)"));
        root.addView(note(T.t(
                "Dotknij nazwy, aby ustawić progi kolorów (żółty / czerwony).",
                "Tap a name to set the color thresholds (yellow / red).")));
        for (int i = 0; i < selected.size(); i++) {
            Metric m = find(selected.get(i));
            root.addView(selectedRow(i, m, selected.get(i)));
        }

        // Pozostałe odczyty pogrupowane jak w Tune Center.
        heading(T.t("Dostępne odczyty", "Available readings"));
        String group = null;
        for (final Metric m : catalog) {
            if (selected.contains(m.id)) {
                continue;
            }
            if (!m.group.equals(group)) {
                group = m.group;
                TextView g = label(group);
                g.setTextColor(DashboardView.LABEL);
                g.setPadding(0, px(10), 0, 0);
                root.addView(g);
            }
            CheckBox add = new CheckBox(this);
            add.setText(m.label + (m.unit.isEmpty() ? "" : " (" + m.unit + ")"));
            add.setOnCheckedChangeListener(new CompoundButton.OnCheckedChangeListener() {
                @Override
                public void onCheckedChanged(CompoundButton b, boolean on) {
                    selected.add(m.id);
                    save();
                    build();
                }
            });
            root.addView(add);
        }
    }

    private View selectedRow(final int index, final Metric m, final String id) {
        LinearLayout row = line();
        TextView name = label(m != null ? m.title() + (m.unit.isEmpty() ? "" : " (" + m.unit + ")") : id + T.t(" (niedostępny)", " (unavailable)"));
        name.setLayoutParams(new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        if (m != null) {
            Threshold t = prefs.threshold(m);
            if (t != null) {
                name.append(T.t("   progi: ", "   thresholds: ") + fmt(t.warn) + " / " + fmt(t.crit));
            }
            name.setOnClickListener(new View.OnClickListener() {
                @Override
                public void onClick(View v) {
                    thresholdDialog(m);
                }
            });
        }
        row.addView(name);
        row.addView(small("▲", index > 0, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                selected.remove(index);
                selected.add(index - 1, id);
                save();
                build();
            }
        }));
        row.addView(small("▼", index < selected.size() - 1, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                selected.remove(index);
                selected.add(index + 1, id);
                save();
                build();
            }
        }));
        row.addView(small("✕", true, new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                selected.remove(index);
                save();
                build();
            }
        }));
        return row;
    }

    private void thresholdDialog(final Metric m) {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        int pad = px(20);
        box.setPadding(pad, px(8), pad, 0);
        Threshold t = prefs.threshold(m);
        box.addView(note(T.t(
                "Kafelek robi się żółty po przekroczeniu progu ostrzegawczego i czerwony po przekroczeniu krytycznego. Gdy próg krytyczny jest niższy od ostrzegawczego, kolor pojawia się przy spadku (np. FPS). Puste pola - bez kolorów.",
                "The tile turns yellow past the warning threshold and red past the critical one. When the critical threshold is lower than the warning one, the color shows on a drop (e.g. FPS). Empty fields - no colors.")));
        final EditText warn = number(T.t("ostrzegawczy", "warning"), t == null ? "" : fmt(t.warn));
        final EditText crit = number(T.t("krytyczny", "critical"), t == null ? "" : fmt(t.crit));
        box.addView(warn);
        box.addView(crit);
        new AlertDialog.Builder(this)
                .setTitle(m.title())
                .setView(box)
                .setPositiveButton(android.R.string.ok, new DialogInterface.OnClickListener() {
                    @Override
                    public void onClick(DialogInterface d, int which) {
                        try {
                            String w = warn.getText().toString().trim().replace(',', '.');
                            String c = crit.getText().toString().trim().replace(',', '.');
                            if (w.isEmpty() && c.isEmpty()) {
                                prefs.setThreshold(m.id, null);
                            } else {
                                double wv = Double.parseDouble(w.isEmpty() ? c : w);
                                double cv = Double.parseDouble(c.isEmpty() ? w : c);
                                prefs.setThreshold(m.id, new Threshold(wv, cv));
                            }
                        } catch (NumberFormatException e) {
                            Toast.makeText(SettingsActivity.this, T.t("Nieprawidłowa liczba", "Invalid number"), Toast.LENGTH_SHORT).show();
                        }
                        build();
                    }
                })
                .setNeutralButton(T.t("Domyślne", "Default"), new DialogInterface.OnClickListener() {
                    @Override
                    public void onClick(DialogInterface d, int which) {
                        prefs.resetThreshold(m.id);
                        build();
                    }
                })
                .setNegativeButton(android.R.string.cancel, null)
                .show();
    }

    private void savePort(EditText port) {
        try {
            int p = Integer.parseInt(port.getText().toString().trim());
            if (p >= 1024 && p <= 65535) {
                prefs.setPort(p);
                return;
            }
        } catch (NumberFormatException e) {
            // niżej
        }
        port.setText(String.valueOf(prefs.port()));
    }

    /** Pobiera katalog z Tune Center (GET /api/v1/metrics). */
    private void fetch() {
        final int port = prefs.port();
        new Thread(new Runnable() {
            @Override
            public void run() {
                String json = null;
                try {
                    HttpURLConnection c = (HttpURLConnection) new URL("http://127.0.0.1:" + port + "/api/v1/metrics").openConnection();
                    c.setConnectTimeout(3000);
                    c.setReadTimeout(3000);
                    try {
                        BufferedReader in = new BufferedReader(new InputStreamReader(c.getInputStream(), "UTF-8"));
                        StringBuilder sb = new StringBuilder();
                        String line;
                        while ((line = in.readLine()) != null) {
                            sb.append(line);
                        }
                        json = sb.toString();
                        Metric.parseCatalog(json);
                    } finally {
                        c.disconnect();
                    }
                } catch (Exception e) {
                    json = null;
                }
                final String result = json;
                runOnUiThread(new Runnable() {
                    @Override
                    public void run() {
                        if (result == null) {
                            Toast.makeText(SettingsActivity.this, T.t("Brak połączenia z Tune Center", "No connection to Tune Center"), Toast.LENGTH_LONG).show();
                            return;
                        }
                        boolean first = catalog.isEmpty();
                        prefs.setCatalog(result);
                        try {
                            catalog = Metric.parseCatalog(result);
                        } catch (JSONException e) {
                            return;
                        }
                        if (first && prefs.selected() == null) {
                            selected.clear();
                            for (String id : Prefs.DEFAULT_IDS) {
                                if (find(id) != null) {
                                    selected.add(id);
                                }
                            }
                        }
                        build();
                    }
                });
            }
        }).start();
    }

    // --- małe pomocnicze widoki ---

    private interface Chosen {
        void chosen(int index);
    }

    private Spinner spinner(String[] items, int at, final Chosen chosen) {
        Spinner s = new Spinner(this);
        ArrayAdapter<String> a = new ArrayAdapter<String>(this, android.R.layout.simple_spinner_item, items);
        a.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
        s.setAdapter(a);
        s.setSelection(at);
        s.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View v, int i, long id) {
                chosen.chosen(i);
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {}
        });
        return s;
    }

    private LinearLayout line() {
        LinearLayout l = new LinearLayout(this);
        l.setOrientation(LinearLayout.HORIZONTAL);
        l.setGravity(Gravity.CENTER_VERTICAL);
        l.setMinimumHeight(px(48));
        return l;
    }

    private TextView label(String text) {
        TextView t = new TextView(this);
        t.setText(text);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16);
        t.setPadding(0, 0, px(12), 0);
        return t;
    }

    private TextView note(String text) {
        TextView t = new TextView(this);
        t.setText(text);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13);
        t.setTextColor(Color.GRAY);
        t.setPadding(0, px(4), 0, px(8));
        return t;
    }

    private void heading(String text) {
        TextView t = new TextView(this);
        t.setText(text);
        t.setTextSize(TypedValue.COMPLEX_UNIT_SP, 18);
        t.setTypeface(Typeface.DEFAULT_BOLD);
        t.setTextColor(DashboardView.ACCENT);
        t.setPadding(0, px(18), 0, px(6));
        root.addView(t);
    }

    private Button small(String text, boolean enabled, View.OnClickListener click) {
        Button b = new Button(this);
        b.setText(text);
        b.setEnabled(enabled);
        b.setMinWidth(0);
        b.setMinimumWidth(px(48));
        b.setOnClickListener(click);
        return b;
    }

    private EditText number(String hint, String value) {
        EditText e = new EditText(this);
        e.setInputType(InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_DECIMAL | InputType.TYPE_NUMBER_FLAG_SIGNED);
        e.setHint(hint);
        e.setText(value);
        return e;
    }

    private static String fmt(double v) {
        return v == Math.rint(v) ? String.valueOf((long) v) : String.valueOf(v);
    }
}
