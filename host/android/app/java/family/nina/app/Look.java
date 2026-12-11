package family.nina.app;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.view.View;
import android.widget.Button;

/**
 * The native shell's share of the Vannevar Memex look: the same palette
 * as the web editor's chrome (white paper, ink, Redbud #9f0f80; plum and a
 * lifted Redbud at night, from res/values*&#47;colors.xml), rounded surfaces,
 * and a Redbud ripple on every touch target, so the bottom bar, the PIN
 * screens, the dialer and the capture panel read as one product with the
 * page they frame. Plain views, no Material dependency.
 */
final class Look {
    private Look() {}

    static int dp(Context ctx, float v) {
        return Math.round(v * ctx.getResources().getDisplayMetrics().density);
    }

    /** `color` at `alpha` (0–255). */
    static int alpha(int color, int alpha) {
        return Color.argb(alpha, Color.red(color), Color.green(color), Color.blue(color));
    }

    static GradientDrawable rounded(int fill, float radiusPx) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(fill);
        d.setCornerRadius(radiusPx);
        return d;
    }

    static GradientDrawable outlined(int fill, int stroke, int strokePx, float radiusPx) {
        GradientDrawable d = rounded(fill, radiusPx);
        d.setStroke(strokePx, stroke);
        return d;
    }

    /** A press ripple in the accent over `content` (null for a bare
     * target). The mask keeps the ripple inside the rounded corners. */
    static RippleDrawable ripple(int accent, Drawable content, float radiusPx) {
        return new RippleDrawable(ColorStateList.valueOf(alpha(accent, 40)), content, rounded(Color.WHITE, radiusPx));
    }

    /** A flat touch target with feedback: transparent until pressed. */
    static void touch(View v, int accent, float radiusPx) {
        v.setBackground(ripple(accent, null, radiusPx));
    }

    /** The one filled action on a screen: accent fill, `onAccent` ink. */
    static void primary(Button b, int accent, int onAccent, float radiusPx) {
        b.setTextColor(onAccent);
        b.setBackground(ripple(onAccent, rounded(accent, radiusPx), radiusPx));
        b.setStateListAnimator(null);
        b.setElevation(radiusPx / 6f);
    }

    /** A secondary action: raised paper with a hairline. */
    static void secondary(Button b, int fg, int surface, int line, int accent, float radiusPx, int strokePx) {
        b.setTextColor(fg);
        b.setBackground(ripple(accent, outlined(surface, line, strokePx, radiusPx), radiusPx));
        b.setStateListAnimator(null);
    }
}
