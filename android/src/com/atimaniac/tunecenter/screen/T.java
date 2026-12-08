package com.atimaniac.tunecenter.screen;

import java.util.Locale;

/** Napisy w dwóch językach (polski albo angielski, według języka urządzenia). */
final class T {
    private T() {}

    static boolean polish() {
        return "pl".equals(Locale.getDefault().getLanguage());
    }

    static String t(String pl, String en) {
        return polish() ? pl : en;
    }
}
