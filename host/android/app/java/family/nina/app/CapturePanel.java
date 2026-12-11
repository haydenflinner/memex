package family.nina.app;

import android.content.Context;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

import org.json.JSONObject;

import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Locale;

/**
 * The Capture tab: Nina Quick's one gesture on a phone. One big red
 * button starts dictation; the same button stops it and queues the
 * capture in the journal, which sends it to `quick-notes`. A thin line of
 * chrome above the button shows the words as the recognizer decodes
 * them and where the last capture is (recording, saved on the phone,
 * in Nina). That chrome is for confidence only: nothing has to be read
 * or confirmed before a capture is sent.
 *
 * Under the button, Attach opens the system picker for files and
 * photos. What is picked goes through the same journal and lands in
 * `quick-notes` beside the dictated captures.
 */
final class CapturePanel {
    interface Host {
        void toggle();

        /** Open the system picker; the files become a capture. */
        void attach();

        /** Open the camera scanner, another kind of capture. */
        void scan();
    }

    static final int RED = Color.rgb(222, 49, 56);
    static final int RED_DOWN = Color.rgb(160, 28, 36);

    private final LinearLayout panel;
    private final TextView status;
    private final TextView words;
    private final ScrollView wordsScroll;
    private final Button record;
    private final TextView hint;
    private final GradientDrawable disc;
    private final int fg;
    private final int muted;

    CapturePanel(Context ctx, Host host, int fg, int mark, int bg) {
        this.fg = fg;
        this.muted = ctx.getColor(R.color.muted);
        int surface = ctx.getColor(R.color.surface);
        int line = ctx.getColor(R.color.line);
        panel = new LinearLayout(ctx);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setGravity(Gravity.CENTER_HORIZONTAL);
        panel.setBackgroundColor(bg);
        int pad = dp(20);
        panel.setPadding(pad, pad, pad, pad);

        status = new TextView(ctx);
        status.setTextColor(mark);
        status.setTextSize(14);
        status.setGravity(Gravity.CENTER);
        status.setMinHeight(dp(28));
        status.setContentDescription("Capture status");
        panel.addView(status, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT));

        // The words as decoded. Muted and small on purpose: it is there
        // to glance at, not to proofread.
        words = new TextView(ctx);
        words.setTextColor(muted);
        words.setTextSize(17);
        words.setLineSpacing(0, 1.15f);
        words.setContentDescription("Decoded words");
        wordsScroll = new ScrollView(ctx);
        wordsScroll.addView(words);
        LinearLayout.LayoutParams wl = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f);
        wl.topMargin = dp(12);
        wl.bottomMargin = dp(12);
        panel.addView(wordsScroll, wl);

        disc = new GradientDrawable();
        disc.setShape(GradientDrawable.OVAL);
        disc.setColor(RED);
        disc.setStroke(dp(6), Color.argb(70, 222, 49, 56));
        record = new Button(ctx);
        // Red means recording here, so the button keeps it; the ripple and
        // the lift are the shell's.
        record.setBackground(new android.graphics.drawable.RippleDrawable(
            android.content.res.ColorStateList.valueOf(Color.argb(60, 255, 255, 255)), disc, null));
        record.setStateListAnimator(null);
        record.setElevation(dp(6));
        record.setText("●");
        record.setTextSize(64);
        record.setTextColor(Color.WHITE);
        record.setAllCaps(false);
        record.setContentDescription("Record");
        record.setOnClickListener(v -> host.toggle());
        FrameLayout holder = new FrameLayout(ctx);
        int size = dp(184);
        holder.addView(record, new FrameLayout.LayoutParams(size, size, Gravity.CENTER));
        panel.addView(holder, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, size + dp(16)));

        hint = new TextView(ctx);
        hint.setTextColor(muted);
        hint.setTextSize(13);
        hint.setGravity(Gravity.CENTER);
        hint.setText("Tap to dictate. Tap again to send.");
        panel.addView(hint, new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(32)));

        Button attach = new Button(ctx);
        attach.setBackground(Look.ripple(mark, Look.outlined(surface, line, Math.max(1, dp(1)), dp(24)), dp(24)));
        attach.setStateListAnimator(null);
        attach.setText("📎  Attach a file or photo");
        attach.setAllCaps(false);
        attach.setTextSize(16);
        attach.setTextColor(mark);
        attach.setContentDescription("Attach a file or photo");
        attach.setOnClickListener(v -> host.attach());
        attach.setPadding(dp(12), 0, dp(12), 0);

        Button scan = new Button(ctx);
        scan.setBackground(Look.ripple(mark, Look.outlined(surface, line, Math.max(1, dp(1)), dp(24)), dp(24)));
        scan.setStateListAnimator(null);
        scan.setText("◈  Scan");
        scan.setAllCaps(false);
        scan.setTextSize(16);
        scan.setTextColor(mark);
        scan.setContentDescription("Scan capture");
        scan.setPadding(dp(12), 0, dp(12), 0);
        scan.setOnClickListener(v -> host.scan());

        LinearLayout doors = new LinearLayout(ctx);
        doors.setOrientation(LinearLayout.HORIZONTAL);
        doors.setGravity(Gravity.CENTER);
        LinearLayout.LayoutParams rowBox = new LinearLayout.LayoutParams(LinearLayout.LayoutParams.MATCH_PARENT, dp(52));
        rowBox.topMargin = dp(8);
        LinearLayout.LayoutParams doorBox = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.MATCH_PARENT, 1f);
        doorBox.leftMargin = dp(5);
        doorBox.rightMargin = dp(5);
        doors.addView(attach, doorBox);
        doors.addView(scan, doorBox);
        panel.addView(doors, rowBox);
    }

    View view() {
        return panel;
    }

    /** One voice state from VoiceCapture.stateJson(). */
    void onState(String json) {
        try {
            JSONObject o = new JSONObject(json);
            String state = o.optString("state");
            boolean rec = "recording".equals(state);
            boolean busy = "processing".equals(state) || "stopping".equals(state) || "starting".equals(state);
            int pending = o.optInt("pending", 0);
            String transcript = o.optString("transcript");
            String engine = o.optString("engine");
            String note = o.optString("note");

            disc.setColor(rec ? RED_DOWN : RED);
            record.setText(rec ? "■" : busy ? "…" : "●");
            record.setContentDescription(rec ? "Stop and send" : "Record");
            hint.setText(rec ? "Listening. Tap to stop and send." : "Tap to dictate. Tap again to send.");

            if (rec || busy || !transcript.isEmpty()) {
                words.setText(transcript.isEmpty() && rec ? "…" : transcript);
                words.setTextColor(rec ? fg : muted);
                words.setTypeface(Typeface.DEFAULT, Typeface.NORMAL);
                wordsScroll.post(() -> wordsScroll.fullScroll(View.FOCUS_DOWN));
            }

            status.setText(statusLine(state, engine, note, pending, o.optJSONObject("lastDelivered"),
                status.getContext().getString(R.string.app_name)));
        } catch (Exception e) {
            status.setText(json);
        }
    }

    /** Where the newest capture is, in one short line. "saved on the
     *  phone" once the journal holds it; "in quick-notes" only after the
     *  page acknowledged a saved card. */
    // r[impl durable.intent.ack]
    static String statusLine(String state, String engine, String note, int pending, JSONObject last, String appName) {
        if ("recording".equals(state)) return "● recording" + (engine.isEmpty() || "unknown".equals(engine) ? "" : " · " + engine);
        if ("permission".equals(state)) return "Android is asking for the microphone";
        if ("processing".equals(state) || "stopping".equals(state)) return "saving on the phone…";
        if ("error".equals(state) && !note.isEmpty()) return note;
        if (pending > 0) {
            return pending == 1 ? "saved on the phone · sending to " + appName
                : "saved on the phone · " + pending + " captures sending to " + appName;
        }
        if (last != null && last.optLong("ackedMs") > 0) {
            String at = new SimpleDateFormat("HH:mm", Locale.getDefault()).format(new Date(last.optLong("ackedMs")));
            int n = last.optInt("words");
            int files = last.optInt("files");
            String what = n > 0 ? " · " + n + (n == 1 ? " word" : " words") : last.optBoolean("audio") ? " · audio" : "";
            if (files > 0) what += " · " + files + (files == 1 ? " file" : " files");
            return "✓ in quick-notes · " + at + what;
        }
        return "ready";
    }

    private static int dp(int v) {
        return (int) (v * android.content.res.Resources.getSystem().getDisplayMetrics().density);
    }
}
