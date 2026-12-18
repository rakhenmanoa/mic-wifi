package com.wirelessmic.alarm;

import android.Manifest;
import android.app.Activity;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.pm.ServiceInfo;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;
import android.util.Log;

import java.io.File;

/**
 * Service de premier plan de mic-wifi.
 *
 * Tant que le micro ou le recepteur tourne, il empeche Android de suspendre le
 * processus (capture et lecture audio continuent ecran eteint ou application en
 * arriere-plan) et maintient le Wi-Fi eveille : verrou multicast (reception des
 * annonces de decouverte en broadcast), verrou Wi-Fi faible latence et verrou
 * CPU partiel. Il est demarre et arrete depuis le moteur Rust, via
 * android/main.cpp.
 */
public class MicWifiService extends Service {
    private static final String TAG = "mic-wifi";
    private static final String CHANNEL_ID = "mic_wifi_active";
    private static final int NOTIFICATION_ID = 4545;
    private static final int NOTIFICATION_PERMISSION_REQUEST = 4546;
    private static final String EXTRA_MICROPHONE = "microphone";
    private static final String EXTRA_SPEAKER = "speaker";

    private WifiManager.MulticastLock multicastLock;
    private WifiManager.WifiLock wifiLock;
    private PowerManager.WakeLock wakeLock;

    // ------------------------------------------------------------------
    // API statique appelee depuis le code natif
    // ------------------------------------------------------------------

    public static void start(Context context, boolean microphone, boolean speaker) {
        try {
            Intent intent = new Intent(context, MicWifiService.class);
            intent.putExtra(EXTRA_MICROPHONE, microphone);
            intent.putExtra(EXTRA_SPEAKER, speaker);
            context.startForegroundService(intent);
        } catch (RuntimeException e) {
            Log.w(TAG, "Demarrage du service de premier plan impossible", e);
        }
    }

    public static void stop(Context context) {
        try {
            context.stopService(new Intent(context, MicWifiService.class));
        } catch (RuntimeException e) {
            Log.w(TAG, "Arret du service de premier plan impossible", e);
        }
    }

    /** Dossier de fichiers externe propre a l'application, ou null. */
    public static String externalFilesPath(Context context) {
        try {
            File dir = context.getExternalFilesDir(null);
            if (dir == null) {
                dir = context.getFilesDir();
            }
            return dir == null ? null : dir.getAbsolutePath();
        } catch (RuntimeException e) {
            Log.w(TAG, "Dossier de fichiers indisponible", e);
            return null;
        }
    }

    /**
     * Android 13+ : sans cette permission la notification du service de premier
     * plan est masquee (le service fonctionne quand meme).
     */
    public static void requestNotificationPermission(Context context) {
        try {
            if (Build.VERSION.SDK_INT < 33 || !(context instanceof Activity)) {
                return;
            }
            Activity activity = (Activity) context;
            if (activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                    != PackageManager.PERMISSION_GRANTED) {
                activity.requestPermissions(
                        new String[] {Manifest.permission.POST_NOTIFICATIONS},
                        NOTIFICATION_PERMISSION_REQUEST);
            }
        } catch (RuntimeException e) {
            Log.w(TAG, "Demande de permission de notification impossible", e);
        }
    }

    // ------------------------------------------------------------------
    // Service
    // ------------------------------------------------------------------

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        boolean microphone = intent != null && intent.getBooleanExtra(EXTRA_MICROPHONE, false);
        boolean speaker = intent != null && intent.getBooleanExtra(EXTRA_SPEAKER, false);

        createChannel();
        Notification notification = buildNotification(microphone, speaker);
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                int type = 0;
                if (microphone && Build.VERSION.SDK_INT >= 30) {
                    type |= ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE;
                }
                if (speaker || !microphone) {
                    type |= ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK;
                }
                startForeground(NOTIFICATION_ID, notification, type);
            } else {
                startForeground(NOTIFICATION_ID, notification);
            }
        } catch (RuntimeException e) {
            // Par exemple SecurityException si RECORD_AUDIO n'est pas accordee :
            // l'audio continue tant que l'application reste au premier plan.
            Log.w(TAG, "startForeground refuse", e);
            stopSelf();
            return START_NOT_STICKY;
        }

        acquireLocks();
        return START_NOT_STICKY;
    }

    @Override
    public void onTaskRemoved(Intent rootIntent) {
        // Application balayee des taches recentes : plus rien ne pilote l'audio.
        stopSelf();
    }

    @Override
    public void onDestroy() {
        releaseLocks();
        stopForeground(true);
        super.onDestroy();
    }

    // ------------------------------------------------------------------
    // Notification
    // ------------------------------------------------------------------

    private void createChannel() {
        NotificationManager manager = getSystemService(NotificationManager.class);
        if (manager == null) {
            return;
        }
        NotificationChannel channel = new NotificationChannel(
                CHANNEL_ID,
                "Micro et r\u00e9cepteur actifs",
                NotificationManager.IMPORTANCE_LOW);
        channel.setDescription("Maintient l'audio r\u00e9seau actif en arri\u00e8re-plan");
        manager.createNotificationChannel(channel);
    }

    private Notification buildNotification(boolean microphone, boolean speaker) {
        String text;
        if (microphone && speaker) {
            text = "Micro et haut-parleur actifs";
        } else if (microphone) {
            text = "Micro actif";
        } else {
            text = "R\u00e9cepteur en \u00e9coute";
        }

        Notification.Builder builder = new Notification.Builder(this, CHANNEL_ID)
                .setContentTitle("Micro Karaok\u00e9 Sans Fil")
                .setContentText(text)
                .setSmallIcon(android.R.drawable.ic_btn_speak_now)
                .setOngoing(true)
                .setCategory(Notification.CATEGORY_SERVICE);

        Intent launch = getPackageManager().getLaunchIntentForPackage(getPackageName());
        if (launch != null) {
            builder.setContentIntent(PendingIntent.getActivity(
                    this, 0, launch,
                    PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT));
        }
        return builder.build();
    }

    // ------------------------------------------------------------------
    // Verrous Wi-Fi / CPU
    // ------------------------------------------------------------------

    private void acquireLocks() {
        try {
            WifiManager wifi = (WifiManager) getApplicationContext()
                    .getSystemService(Context.WIFI_SERVICE);
            if (wifi != null) {
                if (multicastLock == null) {
                    multicastLock = wifi.createMulticastLock("mic-wifi:multicast");
                    multicastLock.setReferenceCounted(false);
                }
                if (!multicastLock.isHeld()) {
                    multicastLock.acquire();
                }
                if (wifiLock == null) {
                    int mode = Build.VERSION.SDK_INT >= 29
                            ? WifiManager.WIFI_MODE_FULL_LOW_LATENCY
                            : WifiManager.WIFI_MODE_FULL_HIGH_PERF;
                    wifiLock = wifi.createWifiLock(mode, "mic-wifi:wifi");
                    wifiLock.setReferenceCounted(false);
                }
                if (!wifiLock.isHeld()) {
                    wifiLock.acquire();
                }
            }
            PowerManager power = (PowerManager) getSystemService(Context.POWER_SERVICE);
            if (power != null) {
                if (wakeLock == null) {
                    wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "mic-wifi:cpu");
                    wakeLock.setReferenceCounted(false);
                }
                if (!wakeLock.isHeld()) {
                    wakeLock.acquire();
                }
            }
        } catch (RuntimeException e) {
            Log.w(TAG, "Verrous Wi-Fi/CPU indisponibles", e);
        }
    }

    private void releaseLocks() {
        try {
            if (multicastLock != null && multicastLock.isHeld()) {
                multicastLock.release();
            }
            if (wifiLock != null && wifiLock.isHeld()) {
                wifiLock.release();
            }
            if (wakeLock != null && wakeLock.isHeld()) {
                wakeLock.release();
            }
        } catch (RuntimeException e) {
            Log.w(TAG, "Liberation des verrous impossible", e);
        }
    }
}
