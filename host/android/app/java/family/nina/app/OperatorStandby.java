package family.nina.app;

import android.app.*;
import android.content.Intent;
import android.os.*;

// Waiting for a call does not use the microphone or an active Telecom call.
// Stop with the task or the host WebView. A service cannot recreate its keys.
public final class OperatorStandby extends Service {
    private PowerManager.WakeLock wake;
    @Override public IBinder onBind(Intent intent) { return null; }

    @Override public int onStartCommand(Intent intent, int flags, int startId) {
        if (!OperatorCalls.state.standby || !MainActivity.deviceGrant(this).allowsNetwork()) {
            stopSelf();
            return START_NOT_STICKY;
        }
        String channel = "operator-standby";
        getSystemService(NotificationManager.class).createNotificationChannel(
            new NotificationChannel(channel, "Operator standby", NotificationManager.IMPORTANCE_LOW));
        PendingIntent open = PendingIntent.getActivity(this, 77, new Intent(this, MainActivity.class),
            PendingIntent.FLAG_IMMUTABLE);
        startForeground(7001, new Notification.Builder(this, channel)
            .setSmallIcon(android.R.drawable.sym_call_incoming)
            .setContentTitle("Operator standby")
            .setContentText("Listening for calls. Turn off standby in Phone.")
            .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
            .setContentIntent(open).setOngoing(true).build());
        if (wake == null) {
            wake = getSystemService(PowerManager.class).newWakeLock(
                PowerManager.PARTIAL_WAKE_LOCK, getPackageName() + ":operator");
            wake.acquire();
        }
        return START_NOT_STICKY;
    }

    @Override public void onDestroy() {
        if (wake != null && wake.isHeld()) wake.release();
        super.onDestroy();
    }
}
