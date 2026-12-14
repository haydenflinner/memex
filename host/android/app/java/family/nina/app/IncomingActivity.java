package family.nina.app;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.view.Gravity;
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
        if (!OperatorCalls.state.matches(token)) { finish(); return; }
        closeScreen();
        screen = new WeakReference<>(this);
        LinearLayout column = new LinearLayout(this);
        column.setOrientation(LinearLayout.VERTICAL);
        column.setGravity(Gravity.CENTER);
        TextView title = new TextView(this);
        title.setText("Operator 0");
        title.setTextSize(32);
        title.setTextColor(getColor(R.color.fg));
        column.addView(title);
        TextView note = new TextView(this);
        note.setText("Incoming voice call");
        note.setTextSize(18);
        note.setTextColor(getColor(R.color.muted));
        column.addView(note);
        int width = (int)(240 * getResources().getDisplayMetrics().density);
        for (String command : new String[]{"answer", "decline"}) {
            Button button = new Button(this);
            button.setText(command.equals("answer") ? "Answer" : "Decline");
            button.setOnClickListener(v -> {
                if (command.equals("decline")) OperatorCalls.decline(token);
                else if (OperatorCalls.state.matches(token)) startActivity(new Intent(this, MainActivity.class)
                    .putExtra(OperatorCalls.TOKEN, token).putExtra(OperatorCalls.ACTION, command));
                finish();
            });
            column.addView(button, width, width / 4);
        }
        setContentView(column);
    }
}
