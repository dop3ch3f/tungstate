package com.ifeanyiibekie.tungstate.photos

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat

/**
 * Keeps smart search's reading going with the screen off, when the person
 * started it by hand ("Build index now"), and shows it in the shade with a
 * Pause button.
 *
 * The reading runs on the app's own Rust threads; this only keeps the
 * process at foreground priority and the processor awake. A data-sync
 * foreground service, whose documented uses include local file processing.
 * Apart from [TransferKeeper] so a transfer and the reading can run at once,
 * each with its own notification.
 */
object ReadingKeeper {
  private const val TAG = "TungstateReading"
  private const val CHANNEL = "reading"
  const val NOTE_ID = 4712
  const val ACTION_PAUSE = "com.ifeanyiibekie.tungstate.photos.PAUSE_READING"

  @Volatile private var pauseAsked = false
  @Volatile var notice: Notice? = null
    private set

  private var wake: PowerManager.WakeLock? = null
  private var service: Service? = null

  @Synchronized
  fun begin(context: Context, first: Notice) {
    val app = context.applicationContext
    notice = first
    pauseAsked = false
    channel(app)
    if (wake == null) {
      val power = app.getSystemService(Context.POWER_SERVICE) as PowerManager
      // A ceiling should a run somehow never end; a full phone reads in
      // well under this.
      wake = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tungstate:reading").apply {
        setReferenceCounted(false)
        acquire(6 * 60 * 60 * 1000L)
      }
    }
    try {
      val intent = Intent(app, ReadingService::class.java)
      if (Build.VERSION.SDK_INT >= 26) app.startForegroundService(intent) else app.startService(intent)
    } catch (e: Exception) {
      // Started from the foreground, so this is rare; the wake lock still
      // holds while the app stays open.
      Log.w(TAG, "could not start the reading service", e)
    }
  }

  /** Shows `next`, and answers whether Pause was pressed since the last time. */
  @Synchronized
  fun update(context: Context, next: Notice): Boolean {
    notice = next
    val app = context.applicationContext
    try {
      manager(app).notify(NOTE_ID, build(app, next))
    } catch (e: SecurityException) {
      // Notifications refused: the reading carries on unseen.
    }
    val pause = pauseAsked
    pauseAsked = false
    return pause
  }

  @Synchronized
  fun end(context: Context) {
    val app = context.applicationContext
    notice = null
    service?.let {
      it.stopForeground(Service.STOP_FOREGROUND_REMOVE)
      it.stopSelf()
    }
    service = null
    manager(app).cancel(NOTE_ID)
    wake?.takeIf { it.isHeld }?.release()
    wake = null
  }

  fun askPause() {
    pauseAsked = true
  }

  /** The app is starting: a notification left by a reading whose process the
   *  system killed would otherwise sit in the shade for ever. */
  @Synchronized
  fun clearStale(context: Context) {
    if (notice == null) manager(context.applicationContext).cancel(NOTE_ID)
  }

  @Synchronized
  fun serviceStarted(svc: Service) {
    val current = notice
    if (current == null) {
      svc.stopSelf()
      return
    }
    service = svc
    val note = build(svc, current)
    if (Build.VERSION.SDK_INT >= 29) {
      svc.startForeground(NOTE_ID, note, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
    } else {
      svc.startForeground(NOTE_ID, note)
    }
  }

  private fun manager(app: Context) = app.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager

  private fun channel(app: Context) {
    if (Build.VERSION.SDK_INT < 26) return
    val channel = NotificationChannel(CHANNEL, "Smart search", NotificationManager.IMPORTANCE_LOW).apply {
      description = "Reading photos for smart search while the screen is off"
    }
    manager(app).createNotificationChannel(channel)
  }

  private fun build(context: Context, n: Notice): Notification {
    val open = context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
      it.flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT
      PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }
    val pause = PendingIntent.getBroadcast(
      context,
      2,
      Intent(context, PauseReadingReceiver::class.java).setAction(ACTION_PAUSE),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )
    return NotificationCompat.Builder(context, CHANNEL)
      .setSmallIcon(android.R.drawable.ic_menu_search)
      .setContentTitle(n.title)
      .setContentText(n.text)
      .setProgress(1000, n.permille, false)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setSilent(true)
      .setCategory(NotificationCompat.CATEGORY_PROGRESS)
      .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
      .setContentIntent(open)
      .addAction(0, "Pause", pause)
      .build()
  }
}

/** The data-sync foreground service; holds no work, only the process. */
class ReadingService : Service() {
  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    ReadingKeeper.serviceStarted(this)
    // Never restarted on its own: reading starts when the person says.
    return START_NOT_STICKY
  }

  override fun onBind(intent: Intent?): IBinder? = null
}

/** Pause on the notification: the reading stops after the photo in hand. */
class PauseReadingReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    if (intent.action == ReadingKeeper.ACTION_PAUSE) ReadingKeeper.askPause()
  }
}
