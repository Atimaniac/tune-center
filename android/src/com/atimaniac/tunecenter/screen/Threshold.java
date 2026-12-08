package com.atimaniac.tunecenter.screen;

/**
 * Progi kolorów kafelka. Gdy próg krytyczny jest wyższy od ostrzegawczego,
 * źle jest przy wzroście (temperatura); gdy niższy - przy spadku (FPS).
 */
final class Threshold {
    static final int NORMAL = 0;
    static final int WARN = 1;
    static final int CRIT = 2;

    final double warn;
    final double crit;

    Threshold(double warn, double crit) {
        this.warn = warn;
        this.crit = crit;
    }

    int level(double v) {
        if (crit >= warn) {
            return v >= crit ? CRIT : v >= warn ? WARN : NORMAL;
        }
        return v <= crit ? CRIT : v <= warn ? WARN : NORMAL;
    }

    /** Domyślne progi: temperatury 80 / 90 °C, FPS 60 / 30; reszta bez kolorów. */
    static Threshold defaults(Metric m) {
        if (m.text) {
            return null;
        }
        if ("fps.avg".equals(m.id) || "fps.low1".equals(m.id)) {
            return new Threshold(60, 30);
        }
        if ("°C".equals(m.unit)) {
            return m.id.startsWith("temp.") && !m.id.contains("procesor") && !m.id.contains("karta") ? new Threshold(60, 70) : new Threshold(80, 90);
        }
        return null;
    }

    /** Zapis w ustawieniach: "warn;crit". */
    String encode() {
        return warn + ";" + crit;
    }

    static Threshold decode(String s) {
        if (s == null) {
            return null;
        }
        String[] p = s.split(";");
        if (p.length != 2) {
            return null;
        }
        try {
            return new Threshold(Double.parseDouble(p[0]), Double.parseDouble(p[1]));
        } catch (NumberFormatException e) {
            return null;
        }
    }
}
