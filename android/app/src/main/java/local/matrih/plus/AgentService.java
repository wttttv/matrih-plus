package local.matrih.plus;

import android.app.*;
import android.content.*;
import android.os.*;

public final class AgentService extends Service {
    static Notification notification(Context context, String channel, String message) {
        Notification.Builder builder;
        if (Build.VERSION.SDK_INT >= 26) {
            NotificationManager nm = context.getSystemService(NotificationManager.class);
            nm.createNotificationChannel(new NotificationChannel(channel, channel, NotificationManager.IMPORTANCE_LOW));
            builder = new Notification.Builder(context, channel);
        } else builder = new Notification.Builder(context);
        PendingIntent open = PendingIntent.getActivity(context, 0, new Intent(context, MainActivity.class),
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
        return builder.setContentTitle("Matrih+").setContentText(message).setSmallIcon(R.drawable.mark)
                .setContentIntent(open).setOngoing(true).build();
    }
    @Override public int onStartCommand(Intent intent, int flags, int id) {
        if (intent != null && "local.matrih.plus.ACTION_STOP".equals(intent.getAction())) {
            stopSelf();
        } else startForeground(1, notification(this, "matrih_agent", "Agent is running"));
        return START_NOT_STICKY;
    }
    @Override public IBinder onBind(Intent intent) { return null; }
}
