package family.nina.app;

import android.content.Context;
import android.graphics.Color;
import android.graphics.Typeface;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

/**
 * The desk's keypad: a native overlay on the Phone tab. Digits feed a
 * plain text field; Call hands the number to the self-managed phone
 * account (PhoneDesk), and the page hears the result through
 * __ninaPhoneEvent. Magic numbers (0, 411, a PIN) are resolved by the
 * page, which owns the desk's directory — the keypad only dials.
 */
final class Dialer {
    interface Host {
        void call(String number);
        void endCall();
        void showWeb();
        void standby(boolean enable);
    }

    private final LinearLayout panel;
    private final TextView digits;
    private final TextView status;
    private final android.widget.Switch standby;
    void refreshStandby() { standby.setChecked(OperatorCalls.state.standby); }

    private String number = "";

    Dialer(Context ctx, Host host, int fg, int mark, int bg) {
        panel = new LinearLayout(ctx);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setGravity(Gravity.CENTER_HORIZONTAL);
        panel.setBackgroundColor(bg);
        int pad = dp(24);
        panel.setPadding(pad, pad, pad, pad);

        standby = new android.widget.Switch(ctx);
        standby.setText("Keep a live connection (uses more battery)   ");
        standby.setTextColor(fg);
        standby.setMinHeight(dp(48));
        standby.setOnClickListener(v -> host.standby(standby.isChecked()));
        refreshStandby();
        panel.addView(standby);
        digits = new TextView(ctx);
        digits.setTextColor(fg);
        digits.setTextSize(34);
        digits.setMinHeight(dp(56));
        digits.setGravity(Gravity.CENTER);
        digits.setHint("number");
        digits.setHintTextColor(Color.argb(110, Color.red(fg), Color.green(fg), Color.blue(fg)));
        panel.addView(digits, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));

        status = new TextView(ctx);
        status.setTextColor(mark);
        status.setTextSize(13);
        status.setGravity(Gravity.CENTER);
        status.setMinHeight(dp(28));
        panel.addView(status, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));

        String[][] keys = {
            {"1", "2", "3"},
            {"4", "5", "6"},
            {"7", "8", "9"},
            {"*", "0", "#"},
        };
        for (String[] row : keys) {
            LinearLayout r = new LinearLayout(ctx);
            r.setGravity(Gravity.CENTER);
            for (String k : row) r.addView(key(ctx, k, fg, mark));
            panel.addView(r, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f));
        }

        LinearLayout actions = new LinearLayout(ctx);
        actions.setGravity(Gravity.CENTER);
        Button erase = action(ctx, "⌫", fg, v -> {
            if (!number.isEmpty()) number = number.substring(0, number.length() - 1);
            digits.setText(number);
        });
        erase.setContentDescription("Delete digit");
        Look.touch(erase, mark, dp(26));
        actions.addView(erase);
        Button call = action(ctx, "Call", mark, v -> {
            if (!number.isEmpty()) host.call(number);
        });
        Look.primary(call, ctx.getColor(R.color.mark_fill), ctx.getColor(R.color.on_mark), dp(26));
        actions.addView(call);
        Button end = action(ctx, "End", END, v -> {
            host.endCall();
        });
        Look.primary(end, END, Color.WHITE, dp(26));
        actions.addView(end);
        panel.addView(actions, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(64)));
    }

    View view() { return panel; }

    void onKey(String k) {
        number += k;
        digits.setText(number);
    }

    void onState(String json) {
        try {
            org.json.JSONObject o = new org.json.JSONObject(json);
            String state = o.optString("state");
            String num = o.optString("number");
            if ("ended".equals(state) || "failed".equals(state) || "idle".equals(state)) {
                number = "";
                digits.setText("");
            }
            status.setText(state + (num.isEmpty() ? "" : " — " + num));
        } catch (Exception e) {
            status.setText(json);
        }
    }

    /** The hang-up red: a meaning, not the brand. */
    private static final int END = Color.rgb(229, 72, 77);

    /** A keypad key: a raised paper disc with a Redbud ripple. */
    private Button key(Context ctx, String label, int fg, int mark) {
        Button b = new Button(ctx);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextSize(26);
        b.setTextColor(fg);
        b.setStateListAnimator(null);
        b.setBackground(Look.ripple(mark, Look.rounded(ctx.getColor(R.color.surface), dp(28)), dp(28)));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        lp.setMargins(dp(6), dp(5), dp(6), dp(5));
        b.setLayoutParams(lp);
        b.setOnClickListener(v -> onKey(label));
        return b;
    }

    private Button action(Context ctx, String label, int color, View.OnClickListener fn) {
        Button b = new Button(ctx);
        b.setText(label);
        b.setAllCaps(false);
        b.setTextSize(15);
        b.setTextColor(color);
        b.setBackgroundColor(Color.TRANSPARENT);
        b.setMinHeight(dp(48));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        lp.setMargins(dp(6), dp(6), dp(6), dp(6));
        b.setLayoutParams(lp);
        b.setOnClickListener(fn);
        return b;
    }

    private static int dp(int v) {
        return (int) (v * android.content.res.Resources.getSystem().getDisplayMetrics().density);
    }
}
