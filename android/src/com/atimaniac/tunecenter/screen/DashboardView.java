package com.atimaniac.tunecenter.screen;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.view.GestureDetector;
import android.view.MotionEvent;
import android.view.View;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Pulpit: pasek u góry (gra, stan połączenia, ustawienia) i kafelki
 * wybranych odczytów, rozłożone tak, żeby cyfry były jak największe.
 */
final class DashboardView extends View {
    interface Listener {
        void onSettings();
    }

    /** Kafelek: odczyt i jego progi kolorów (`null` - bez kolorów). */
    static final class Tile {
        final Metric metric;
        final Threshold threshold;

        Tile(Metric metric, Threshold threshold) {
            this.metric = metric;
            this.threshold = threshold;
        }
    }

    static final int BG = Color.rgb(6, 16, 31);
    static final int CARD = Color.rgb(13, 31, 58);
    static final int LABEL = Color.rgb(120, 220, 120);
    static final int UNIT = Color.rgb(159, 179, 204);
    static final int ACCENT = Color.rgb(56, 182, 255);
    static final int WARN = Color.rgb(255, 194, 74);
    static final int CRIT = Color.rgb(255, 90, 90);

    private final float dp;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final GestureDetector gestures;
    private Listener listener;

    private List<Tile> tiles = new ArrayList<Tile>();
    private Map<String, Object> values = new HashMap<String, Object>();
    private int columns;
    private int state = StreamClient.CONNECTING;
    private String game;
    private String hint;

    DashboardView(Context c) {
        super(c);
        dp = c.getResources().getDisplayMetrics().density;
        setBackgroundColor(BG);
        gestures = new GestureDetector(c, new GestureDetector.SimpleOnGestureListener() {
            @Override
            public boolean onDown(MotionEvent e) {
                return true;
            }

            @Override
            public boolean onSingleTapUp(MotionEvent e) {
                // Przycisk ustawień w prawym górnym rogu.
                if (e.getY() < header() && e.getX() > getWidth() - header() * 2) {
                    open();
                    return true;
                }
                return false;
            }

            @Override
            public void onLongPress(MotionEvent e) {
                open();
            }
        });
    }

    private void open() {
        if (listener != null) {
            listener.onSettings();
        }
    }

    void setListener(Listener l) {
        listener = l;
    }

    void setTiles(List<Tile> tiles, int columns) {
        this.tiles = tiles;
        this.columns = columns;
        invalidate();
    }

    void setValues(Map<String, Object> values) {
        this.values = values;
        Object g = values.get("game.name");
        game = g == null ? null : String.valueOf(g);
        invalidate();
    }

    void setState(int state) {
        if (this.state != state) {
            this.state = state;
            invalidate();
        }
    }

    /** Podpowiedź na środku ekranu (np. jak połączyć tablet); `null` - brak. */
    void setHint(String hint) {
        this.hint = hint;
        invalidate();
    }

    @Override
    public boolean onTouchEvent(MotionEvent e) {
        return gestures.onTouchEvent(e) || super.onTouchEvent(e);
    }

    private float header() {
        return 44 * dp;
    }

    @Override
    protected void onDraw(Canvas c) {
        float w = getWidth();
        float h = getHeight();
        float head = header();
        float pad = 10 * dp;

        // Pasek: nazwa gry albo programu, stan, ustawienia.
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(Color.rgb(10, 42, 82));
        c.drawRect(0, 0, w, head, paint);
        paint.setTypeface(Typeface.DEFAULT_BOLD);
        paint.setTextSize(17 * dp);
        paint.setColor(Color.WHITE);
        String title = game != null && !game.isEmpty() ? game : "Tune Center";
        c.drawText(ellipsize(title, w * 0.6f), pad + 4 * dp, head / 2 + 6 * dp, paint);

        String status;
        int dot;
        if (state == StreamClient.CONNECTED) {
            status = T.t("połączono", "connected");
            dot = LABEL;
        } else if (state == StreamClient.UNAUTHORIZED) {
            status = T.t("zły kod", "wrong code");
            dot = CRIT;
        } else if (state == StreamClient.CONNECTING) {
            status = T.t("łączenie...", "connecting...");
            dot = WARN;
        } else {
            status = T.t("brak połączenia", "offline");
            dot = CRIT;
        }
        paint.setTypeface(Typeface.DEFAULT);
        paint.setTextSize(13 * dp);
        float gearX = w - head;
        float sw = paint.measureText(status);
        paint.setColor(UNIT);
        c.drawText(status, gearX - sw - 4 * dp, head / 2 + 5 * dp, paint);
        paint.setColor(dot);
        c.drawCircle(gearX - sw - 14 * dp, head / 2, 5 * dp, paint);
        // Ikona ustawień: trzy kreski.
        paint.setColor(Color.WHITE);
        for (int i = -1; i <= 1; i++) {
            float y = head / 2 + i * 6 * dp;
            c.drawRect(gearX + 12 * dp, y - 1.2f * dp, gearX + head - 12 * dp, y + 1.2f * dp, paint);
        }

        float top = head + pad;
        if (hint != null) {
            drawHint(c, hint, pad, top, w - pad, h - pad);
            return;
        }
        int n = tiles.size();
        if (n == 0) {
            return;
        }
        float areaW = w - pad * 2;
        float areaH = h - top - pad;
        int cols = columns > 0 ? Math.min(columns, n) : bestColumns(n, areaW, areaH, pad);
        int rows = (n + cols - 1) / cols;
        float tw = (areaW - pad * (cols - 1)) / cols;
        float th = Math.min((areaH - pad * (rows - 1)) / rows, tw * 1.1f);
        for (int i = 0; i < n; i++) {
            float x = pad + (i % cols) * (tw + pad);
            float y = top + (i / cols) * (th + pad);
            drawTile(c, tiles.get(i), x, y, tw, th);
        }
    }

    /** Liczba kolumn, przy której kafelki (proporcje ok. 3:2) są największe. */
    static int bestColumns(int n, float w, float h, float gap) {
        int best = 1;
        float bestSize = 0;
        for (int cols = 1; cols <= n; cols++) {
            int rows = (n + cols - 1) / cols;
            float tw = (w - gap * (cols - 1)) / cols;
            float th = (h - gap * (rows - 1)) / rows;
            float size = Math.min(tw, th * 1.5f);
            if (size > bestSize) {
                bestSize = size;
                best = cols;
            }
        }
        return best;
    }

    private void drawTile(Canvas c, Tile t, float x, float y, float w, float h) {
        Metric m = t.metric;
        Object v = values.get(m.id);
        int level = Threshold.NORMAL;
        if (t.threshold != null && v instanceof Number) {
            level = t.threshold.level(((Number) v).doubleValue());
        }
        float r = 12 * dp;
        rect.set(x, y, x + w, y + h);
        paint.setStyle(Paint.Style.FILL);
        paint.setColor(CARD);
        c.drawRoundRect(rect, r, r, paint);
        if (level != Threshold.NORMAL) {
            paint.setStyle(Paint.Style.STROKE);
            paint.setStrokeWidth(3 * dp);
            paint.setColor(level == Threshold.CRIT ? CRIT : WARN);
            rect.inset(1.5f * dp, 1.5f * dp);
            c.drawRoundRect(rect, r, r, paint);
            paint.setStyle(Paint.Style.FILL);
        }

        float inner = 12 * dp;
        float labelSize = clamp(h * 0.12f, 11 * dp, 22 * dp);
        paint.setTypeface(Typeface.DEFAULT);
        paint.setTextSize(labelSize);
        paint.setColor(LABEL);
        c.drawText(ellipsize(m.title().toUpperCase(), w - inner * 2), x + inner, y + inner + labelSize, paint);

        String text = m.format(v);
        String unit = v == null || m.unit.isEmpty() ? "" : m.unit;
        float room = w - inner * 2;
        float avail = h - inner * 3 - labelSize;
        float size = m.text ? Math.min(avail * 0.5f, 40 * dp) : avail * 0.8f;
        paint.setTypeface(Typeface.DEFAULT_BOLD);
        // Zmniejszanie, aż wartość z jednostką zmieści się w kafelku.
        while (size > 10 * dp) {
            paint.setTextSize(size);
            float tw = paint.measureText(text);
            paint.setTextSize(size * 0.45f);
            float uw = unit.isEmpty() ? 0 : paint.measureText(" " + unit);
            if (tw + uw <= room) {
                break;
            }
            size *= 0.92f;
        }
        paint.setTextSize(size);
        float tw = paint.measureText(text);
        float base = y + inner + labelSize + (avail + size * 0.72f) / 2 + inner * 0.5f;
        paint.setColor(level == Threshold.CRIT ? CRIT : level == Threshold.WARN ? WARN : Color.WHITE);
        if (m.text) {
            text = ellipsize(text, room);
        }
        c.drawText(text, x + inner, base, paint);
        if (!unit.isEmpty()) {
            paint.setTypeface(Typeface.DEFAULT);
            paint.setTextSize(size * 0.45f);
            paint.setColor(UNIT);
            c.drawText(" " + unit, x + inner + tw, base, paint);
        }
    }

    private void drawHint(Canvas c, String text, float left, float top, float right, float bottom) {
        paint.setTypeface(Typeface.DEFAULT);
        paint.setTextSize(18 * dp);
        paint.setColor(UNIT);
        float width = right - left;
        List<String> lines = new ArrayList<String>();
        for (String para : text.split("\n")) {
            StringBuilder line = new StringBuilder();
            for (String word : para.split(" ")) {
                String next = line.length() == 0 ? word : line + " " + word;
                if (paint.measureText(next) > width * 0.9f && line.length() > 0) {
                    lines.add(line.toString());
                    line = new StringBuilder(word);
                } else {
                    line = new StringBuilder(next);
                }
            }
            lines.add(line.toString());
        }
        float lh = 26 * dp;
        float y = top + Math.max(0, (bottom - top - lines.size() * lh) / 2) + lh;
        for (String l : lines) {
            c.drawText(l, left + (width - paint.measureText(l)) / 2, y, paint);
            y += lh;
        }
    }

    private String ellipsize(String s, float width) {
        if (paint.measureText(s) <= width) {
            return s;
        }
        while (s.length() > 1 && paint.measureText(s + "…") > width) {
            s = s.substring(0, s.length() - 1);
        }
        return s + "…";
    }

    private static float clamp(float v, float lo, float hi) {
        return Math.max(lo, Math.min(hi, v));
    }
}
