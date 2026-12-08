package com.slgotting.zenassistant;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import com.slgotting.steezen.common.BaseApp;
import com.slgotting.steezen.common.Core;
import com.slgotting.steezen.common.Dictation;
import org.json.JSONObject;

public class App extends BaseApp {
    private static final String[] GESTURES = {"assistant_action", "earbud_action"};

    @Override
    public void onCreate() {
        super.onCreate();
        SharedPreferences prefs = getSharedPreferences("ui", MODE_PRIVATE);
        if (prefs.getBoolean("defaults_set", false)) return;
        try {
            JSONObject s = Core.settings();
            for (String k : GESTURES) s.put(k, Dictation.ASSISTANT);
            Core.save(s);
            prefs.edit().putBoolean("defaults_set", true).apply();
        } catch (Exception ignored) {
        }
    }

    @Override
    protected Dictation.Actions actions() {
        return new Dictation.Actions() {
            @Override
            public String problem(Context c, String act) {
                return switch (act) {
                    case Dictation.ASSISTANT -> AgentBridge.problem(c);
                    default -> null;
                };
            }

            @Override
            public void done(Context c, String act, boolean deliver, String text) {
                if (Dictation.ASSISTANT.equals(act)) AgentBridge.send(c, text);
                else if (Dictation.DICTATE.equals(act)) output(c, deliver, text);
            }
        };
    }

    private static void output(Context c, boolean deliver, String text) {
        JSONObject s = Core.settings();
        boolean clip = s.optBoolean("output_clipboard", true);
        if (clip) c.getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("Zen Assistant", text));
        if (!deliver || !s.optBoolean("output_cursor", true)) {
            Dictation.toast(c, (clip ? "Copied: " : "Done: ") + text);
        } else if (!AgentBridge.enabled(c, KeyService.class)) {
            Dictation.toast(c, (clip ? "Copied" : "Not pasted") + " (turn on Zen push-to-talk to paste): " + text);
        } else {
            c.sendBroadcast(new Intent(KeyService.PASTE).setPackage(c.getPackageName()).putExtra("text", text).putExtra("clip", clip));
        }
    }
}
