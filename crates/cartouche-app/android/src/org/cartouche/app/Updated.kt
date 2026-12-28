package org.cartouche.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/**
 * Android stopped the app to replace it, and lets no app come back by itself: a notification, without
 * a sound, says that the new version is there and opens it. Not allowed to show it, Android drops it.
 */
class Updated : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED || Updates.isInFront) return
        val notifications = context.getSystemService(NotificationManager::class.java) ?: return
        val name = context.getString(R.string.updates)
        notifications.createNotificationChannel(
            NotificationChannel(CHANNEL, name, NotificationManager.IMPORTANCE_LOW),
        )
        val app = context.packageManager.getLaunchIntentForPackage(context.packageName) ?: return
        val version = context.packageManager.getPackageInfo(context.packageName, 0).versionName
        val notification = Notification.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setColor(context.getColor(R.color.icon_ground))
            .setContentTitle(context.getString(R.string.updated))
            .setContentText(context.getString(R.string.updated_open, version))
            .setContentIntent(PendingIntent.getActivity(context, 0, app, PendingIntent.FLAG_IMMUTABLE))
            .setAutoCancel(true)
            .build()
        notifications.notify(ID, notification)
    }

    companion object {
        const val ID = 1
        private const val CHANNEL = "updates"
    }
}
