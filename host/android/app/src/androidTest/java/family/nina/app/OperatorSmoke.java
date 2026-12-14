package family.nina.app;

import android.app.*;
import android.content.*;
import android.os.*;
import android.service.notification.StatusBarNotification;
import java.util.concurrent.atomic.AtomicReference;

// r[verify host.android.ring]
// Run only on a disposable emulator with -PisolatedDebug and notification
// permission. The call begins at the native boundary, without a keeper.
public final class OperatorSmoke extends Instrumentation {
    @Override public void onCreate(Bundle args) { super.onCreate(args); start(); }

    @Override public void onStart() {
        Bundle result = new Bundle();
        Context context = getTargetContext();
        if (!context.getPackageName().endsWith(".sandbox")) {
            result.putString("error", "Requires isolatedDebug");
            finish(Activity.RESULT_CANCELED, result);
            return;
        }
        MainActivity host = (MainActivity) startActivitySync(new Intent(context, MainActivity.class)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK).putExtra("mode", "full"));
        OperatorCalls calls = host.androidHost.calls;
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        AtomicReference<String> action = new AtomicReference<>();
        try {
            runOnMainSync(() -> calls.standby(true));
            await(manager, 7001);
            runOnMainSync(() -> host.moveTaskToBack(true));
            SystemClock.sleep(1000);
            runOnMainSync(() -> calls.ring("sample", "Test caller", action::set));
            Notification n = await(manager, OperatorCalls.ID);
            if (!Notification.CATEGORY_CALL.equals(n.category) || n.actions.length != 2
                || manager.getNotificationChannel(n.getChannelId()).getSound() == null)
                throw new AssertionError("Missing call controls or sound");
            n.actions[0].actionIntent.send();
            for (int i = 0; i < 50 && action.get() == null; i++) SystemClock.sleep(100);
            if (!"decline".equals(action.get())) throw new AssertionError("No decline");
            action.set(null);
            runOnMainSync(() -> calls.ring("second", "Test caller", action::set));
            Notification second = await(manager, OperatorCalls.ID);
            second.actions[1].actionIntent.send();
            for (int i = 0; i < 50 && action.get() == null; i++) SystemClock.sleep(100);
            if (!"answer".equals(action.get())) throw new AssertionError("No answer");
            // r[verify host.android.files]
            ProjectFiles project = new ProjectFiles(context);
            project.request(new org.json.JSONObject().put("op", "userEvent")
                .put("event", new org.json.JSONObject().put("id", "smoke").put("kind", "ask")));
            java.io.File log = context.getFileStreamPath("user-event.jsonl");
            if ((android.system.Os.stat(log.getPath()).st_mode & 0777) != 0600) throw new AssertionError("Event permissions");
            if (!project.request(new org.json.JSONObject().put("op", "userEvent")).toString().contains("smoke"))
                throw new AssertionError("Missing event");
            result.putString("result", "Standby, background call, Decline, Answer and private log passed");
        } catch (Throwable e) { result.putString("error", e.toString()); }
        finally { runOnMainSync(calls::close); }
        finish(result.containsKey("error") ? Activity.RESULT_CANCELED : Activity.RESULT_OK, result);
    }

    private static Notification await(NotificationManager manager, int id) {
        for (int i = 0; i < 60; i++) {
            for (StatusBarNotification posted : manager.getActiveNotifications())
                if (posted.getId() == id) return posted.getNotification();
            SystemClock.sleep(100);
        }
        throw new AssertionError("Missing notification " + id);
    }
}
