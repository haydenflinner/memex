package family.nina.app;

import android.app.*;
import android.content.Intent;
import android.os.IBinder;

// Waiting for a call does not use the microphone or an active Telecom call.
// Stop with the task or the host WebView. A service cannot recreate its keys.
//
// The service keeps the process and its keeper link, and nothing else. It
// holds no wakelock: the CPU sleeps between packets. The keeper's slow beat
// arrives as a packet and wakes the phone; data from the core takes a short
// wakelock in MainActivity, and a ring takes one in OperatorCalls.
// r[impl host.android.lean-standby]
public final class OperatorStandby extends Service {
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
            .setContentTitle("Keeping a live connection")
            .setContentText("Calls ring at once. Turn this off in Phone to save battery.")
            .setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
            .setContentIntent(open).setOngoing(true).build());
        return START_NOT_STICKY;
    }
}
