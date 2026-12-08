package com.atimaniac.tunecenter.screen;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;

/** Odczyt z katalogu Tune Center (GET /api/v1/metrics). */
final class Metric {
    final String id;
    final String label;
    final String group;
    final String unit;
    final boolean text;
    final int decimals;

    Metric(String id, String label, String group, String unit, boolean text, int decimals) {
        this.id = id;
        this.label = label;
        this.group = group;
        this.unit = unit;
        this.text = text;
        this.decimals = decimals;
    }

    /** Nazwa z grupą, np. "GPU · Temperatura". */
    String title() {
        return group.isEmpty() ? label : group + " · " + label;
    }

    /** Wartość do pokazania (bez jednostki); brak odczytu to "--". */
    String format(Object value) {
        if (value == null) {
            return "--";
        }
        if (text || !(value instanceof Number)) {
            return String.valueOf(value);
        }
        double v = ((Number) value).doubleValue();
        return String.format(java.util.Locale.US, "%." + Math.max(0, Math.min(3, decimals)) + "f", v);
    }

    /** Katalog z JSON: {"metrics":[{id,label,group,unit,kind,decimals}]}. */
    static List<Metric> parseCatalog(String json) throws JSONException {
        JSONArray list = new JSONObject(json).getJSONArray("metrics");
        List<Metric> out = new ArrayList<Metric>(list.length());
        for (int i = 0; i < list.length(); i++) {
            JSONObject m = list.getJSONObject(i);
            out.add(new Metric(
                    m.getString("id"),
                    m.optString("label", m.getString("id")),
                    m.optString("group", ""),
                    m.optString("unit", ""),
                    "text".equals(m.optString("kind", "number")),
                    m.optInt("decimals", 0)));
        }
        return out;
    }

    /** Wartości z JSON: {"t":ms,"v":{"id":1.5,"tekst":"...","brak":null}}. */
    static Map<String, Object> parseValues(String json) throws JSONException {
        JSONObject v = new JSONObject(json).getJSONObject("v");
        Map<String, Object> out = new HashMap<String, Object>();
        Iterator<String> keys = v.keys();
        while (keys.hasNext()) {
            String k = keys.next();
            out.put(k, v.isNull(k) ? null : v.get(k));
        }
        return out;
    }
}
