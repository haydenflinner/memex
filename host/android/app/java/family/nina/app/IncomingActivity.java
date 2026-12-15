package family.nina.app;

import android.app.Activity;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Bundle;
import android.view.*;
import android.widget.*;
import java.lang.ref.WeakReference;

// Only the call controls may cover the lock screen. Answer opens the
// regular activity behind device authentication and the app PIN.
public final class IncomingActivity extends Activity {
    private static WeakReference<IncomingActivity> screen = new WeakReference<>(null);

    static void closeScreen() {
        IncomingActivity activity = screen.get();
        if (activity != null) activity.finish();
    }

    @Override protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        String token = getIntent().getStringExtra(OperatorCalls.TOKEN);
        boolean pushed = getIntent().getBooleanExtra(PushRing.EXTRA, false);
        if (pushed ? !PushRing.matches(token) : !OperatorCalls.state.matches(token)) { finish(); return; }
        String asked = getIntent().getStringExtra(OperatorCalls.ACTION);
        if (pushed && "answer".equals(asked)) { PushRing.answer(this, token); finish(); return; }
        if (pushed && "decline".equals(asked)) { PushRing.decline(this, token); finish(); return; }
        closeScreen();
        screen = new WeakReference<>(this);
        Runnable answer = () -> {
            if (pushed) PushRing.answer(this, token);
            else if (OperatorCalls.state.matches(token)) startActivity(new Intent(this, MainActivity.class)
                .putExtra(OperatorCalls.TOKEN, token).putExtra(OperatorCalls.ACTION, "answer"));
            finish();
        };
        Runnable decline = () -> {
            if (pushed) PushRing.decline(this, token);
            else OperatorCalls.decline(token);
            finish();
        };
        setContentView(callScreen(answer, decline));
    }

    @Override protected void onDestroy() {
        if (pulse != null) pulse.cancel();
        super.onDestroy();
    }

    private android.animation.AnimatorSet pulse;

    private int dp(float v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    private TextView text(String s, float sp, int color, boolean bold) {
        TextView t = new TextView(this);
        t.setText(s);
        t.setTextSize(sp);
        t.setTextColor(color);
        t.setGravity(Gravity.CENTER_HORIZONTAL);
        if (bold) t.setTypeface(android.graphics.Typeface.create("sans-serif-medium", android.graphics.Typeface.BOLD));
        return t;
    }

    /**
     * The call screen of a phone: a dark ground edge to edge, the caller's
     * badge with a slow pulse in the middle, and round red Decline and green
     * Answer buttons at thumb height.
     */
    private View callScreen(Runnable answer, Runnable decline) {
        int fg = getColor(R.color.call_fg), muted = getColor(R.color.call_muted);
        GradientDrawable ground = new GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM,
            new int[]{getColor(R.color.call_top), getColor(R.color.call_bottom)});
        getWindow().setBackgroundDrawable(ground);
        getWindow().setStatusBarColor(Color.TRANSPARENT);
        getWindow().setNavigationBarColor(Color.TRANSPARENT);
        getWindow().setDecorFitsSystemWindows(false);
        // The window has no decor before setContentView, and the bars'
        // controller lives on the decor: make it first.
        getWindow().getDecorView();
        WindowInsetsController bars = getWindow().getInsetsController();
        if (bars != null) bars.setSystemBarsAppearance(0,
            WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setGravity(Gravity.CENTER_HORIZONTAL);
        root.setOnApplyWindowInsetsListener((v, insets) -> {
            android.graphics.Insets i = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            v.setPadding(i.left + dp(24), i.top + dp(56), i.right + dp(24), i.bottom + dp(48));
            return WindowInsets.CONSUMED;
        });

        TextView kicker = text("VANNEVAR · VOICE CALL", 12, muted, false);
        kicker.setLetterSpacing(0.18f);
        root.addView(kicker);

        // The badge: a Redbud disc with the number, and a ring that swells
        // and fades behind it while the call rings.
        FrameLayout badge = new FrameLayout(this);
        int disc = dp(116), halo = dp(176);
        View ring = new View(this);
        GradientDrawable ringShape = new GradientDrawable();
        ringShape.setShape(GradientDrawable.OVAL);
        ringShape.setColor(getColor(R.color.mark_fill));
        ring.setBackground(ringShape);
        ring.setAlpha(0.35f);
        badge.addView(ring, new FrameLayout.LayoutParams(disc, disc, Gravity.CENTER));
        TextView mark = text("0", 52, Color.WHITE, true);
        mark.setGravity(Gravity.CENTER);
        GradientDrawable discShape = new GradientDrawable(GradientDrawable.Orientation.TL_BR,
            new int[]{0xFFC026A8, getColor(R.color.mark_fill)});
        discShape.setShape(GradientDrawable.OVAL);
        mark.setBackground(discShape);
        mark.setElevation(dp(8));
        mark.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        badge.addView(mark, new FrameLayout.LayoutParams(disc, disc, Gravity.CENTER));
        LinearLayout.LayoutParams badgeAt = new LinearLayout.LayoutParams(halo, halo);
        badgeAt.topMargin = dp(40);
        root.addView(badge, badgeAt);
        pulse = new android.animation.AnimatorSet();
        android.animation.ObjectAnimator grow = android.animation.ObjectAnimator.ofFloat(ring, View.SCALE_X, 1f, 1.5f);
        android.animation.ObjectAnimator growY = android.animation.ObjectAnimator.ofFloat(ring, View.SCALE_Y, 1f, 1.5f);
        android.animation.ObjectAnimator fade = android.animation.ObjectAnimator.ofFloat(ring, View.ALPHA, 0.4f, 0f);
        for (android.animation.ObjectAnimator o : new android.animation.ObjectAnimator[]{grow, growY, fade}) {
            o.setRepeatCount(android.animation.ValueAnimator.INFINITE);
            o.setDuration(1600);
        }
        pulse.playTogether(grow, growY, fade);
        pulse.setInterpolator(new android.view.animation.DecelerateInterpolator());
        pulse.start();

        TextView title = text("Operator 0", 34, fg, true);
        title.setAccessibilityHeading(true);
        LinearLayout.LayoutParams titleAt = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        titleAt.topMargin = dp(28);
        root.addView(title, titleAt);
        TextView note = text("Incoming voice call", 17, muted, false);
        LinearLayout.LayoutParams noteAt = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        noteAt.topMargin = dp(6);
        root.addView(note, noteAt);

        View space = new View(this);
        root.addView(space, new LinearLayout.LayoutParams(0, 0, 1f));

        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.addView(callButton("Decline", "Decline the call", R.drawable.ic_call_end, R.color.call_decline, decline),
            new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        row.addView(callButton("Answer", "Answer the call", R.drawable.ic_call, R.color.call_answer, answer),
            new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));
        root.addView(row, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        root.setContentDescription("Incoming voice call to Operator 0");
        return root;
    }

    /** One round call button with its icon and a label under it. */
    private View callButton(String label, String spoken, int icon, int color, Runnable act) {
        LinearLayout cell = new LinearLayout(this);
        cell.setOrientation(LinearLayout.VERTICAL);
        cell.setGravity(Gravity.CENTER_HORIZONTAL);
        ImageButton button = new ImageButton(this);
        GradientDrawable fill = new GradientDrawable();
        fill.setShape(GradientDrawable.OVAL);
        fill.setColor(getColor(color));
        GradientDrawable mask = new GradientDrawable();
        mask.setShape(GradientDrawable.OVAL);
        mask.setColor(Color.WHITE);
        button.setBackground(new RippleDrawable(ColorStateList.valueOf(0x55FFFFFF), fill, mask));
        button.setImageResource(icon);
        button.setScaleType(ImageView.ScaleType.CENTER_INSIDE);
        int pad = dp(20);
        button.setPadding(pad, pad, pad, pad);
        button.setElevation(dp(6));
        button.setContentDescription(spoken);
        button.setOnClickListener(v -> act.run());
        cell.addView(button, new LinearLayout.LayoutParams(dp(76), dp(76)));
        TextView name = text(label, 15, getColor(R.color.call_fg), false);
        name.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        LinearLayout.LayoutParams nameAt = new LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        nameAt.topMargin = dp(10);
        cell.addView(name, nameAt);
        return cell;
    }
}
