package com.atimaniac.tunecenter.screen;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

/**
 * Otwiera pulpit po podłączeniu kabla, gdy włączono to w ustawieniach.
 * Działa do Androida 9; od Androida 10 system nie pozwala aplikacji w tle
 * otwierać okien.
 */
public final class PowerReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context c, Intent intent) {
        if (!Intent.ACTION_POWER_CONNECTED.equals(intent.getAction()) || !new Prefs(c).startOnPower()) {
            return;
        }
        Intent open = new Intent(c, MainActivity.class);
        open.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        c.startActivity(open);
    }
}
