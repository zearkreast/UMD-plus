package io.universaldownloader.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Bundle
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import org.json.JSONObject

/**
 * Keeps the process in the foreground while downloads or conversions run.
 *
 * It does no work of its own -- the Rust core does that -- but without it
 * Android freezes a backgrounded app within seconds, so a download would stop
 * as soon as the user switched apps or turned the screen off. It exists only
 * while there is something to protect.
 */
class BackgroundWorkService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val notification = build(this, intent)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIFICATION_ID, notification)
        }
        running = true
        return START_NOT_STICKY
    }

    /** Android 15 caps data-sync services at six hours a day. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        stopSelf()
    }

    override fun onDestroy() {
        running = false
        super.onDestroy()
    }

    companion object {
        private const val CHANNEL_ID = "background-work"
        private const val NOTIFICATION_ID = 7310
        private const val EXTRA_DOWNLOADS = "downloads"
        private const val EXTRA_CONVERSIONS = "conversions"
        private const val EXTRA_LANGUAGE = "language"
        private const val EXTRA_PERCENT = "percent"
        private const val EXTRA_HYPER_ISLAND = "hyperIsland"

        @Volatile
        private var running = false

        fun update(
            context: Context,
            downloads: Int,
            conversions: Int,
            language: String,
            percent: Int = -1,
            hyperIsland: Boolean = false,
        ) {
            val intent = Intent(context, BackgroundWorkService::class.java)
                .putExtra(EXTRA_DOWNLOADS, downloads)
                .putExtra(EXTRA_CONVERSIONS, conversions)
                .putExtra(EXTRA_LANGUAGE, language)
                .putExtra(EXTRA_PERCENT, percent)
                .putExtra(EXTRA_HYPER_ISLAND, hyperIsland)

            if (running) {
                val manager = context.getSystemService(NotificationManager::class.java)
                manager.notify(NOTIFICATION_ID, build(context, intent))
            } else {
                ContextCompat.startForegroundService(context, intent)
            }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, BackgroundWorkService::class.java))
        }

        private fun build(context: Context, intent: Intent?): Notification {
            val downloads = intent?.getIntExtra(EXTRA_DOWNLOADS, 0) ?: 0
            val conversions = intent?.getIntExtra(EXTRA_CONVERSIONS, 0) ?: 0
            val turkish = intent?.getStringExtra(EXTRA_LANGUAGE) == "tr"
            val percent = intent?.getIntExtra(EXTRA_PERCENT, -1) ?: -1
            val hyperIsland = intent?.getBooleanExtra(EXTRA_HYPER_ISLAND, false) ?: false

            val manager = context.getSystemService(NotificationManager::class.java)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                val name = if (turkish) "Arka plan işleri" else "Background work"
                manager.createNotificationChannel(
                    NotificationChannel(CHANNEL_ID, name, NotificationManager.IMPORTANCE_LOW)
                )
            }

            val parts = mutableListOf<String>()
            if (downloads > 0) {
                parts.add(if (turkish) "$downloads indirme" else if (downloads == 1) "1 download" else "$downloads downloads")
            }
            if (conversions > 0) {
                parts.add(if (turkish) "$conversions dönüştürme" else if (conversions == 1) "1 conversion" else "$conversions conversions")
            }
            val baseText = if (turkish) "${parts.joinToString(", ")} sürüyor" else "${parts.joinToString(", ")} in progress"
            val hasPercent = percent in 0..100
            val text = if (hasPercent) "$baseText · $percent%" else baseText

            val open = PendingIntent.getActivity(
                context,
                0,
                Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )

            val builder = NotificationCompat.Builder(context, CHANNEL_ID)
                .setSmallIcon(R.drawable.ic_stat_mark)
                .setContentTitle("UMD+")
                .setContentText(text)
                .setContentIntent(open)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setSilent(true)
                .setCategory(NotificationCompat.CATEGORY_PROGRESS)
                .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
                .setProgress(if (hasPercent) 100 else 0, if (hasPercent) percent else 0, !hasPercent)

            if (Build.VERSION.SDK_INT >= 36) {
                try {
                    builder.javaClass
                        .getMethod("setRequestPromotedOngoing", Boolean::class.javaPrimitiveType)
                        .invoke(builder, true)
                } catch (ignored: Exception) {
                }
            }

            if (hyperIsland || isHyperOsDevice()) {
                val extras = Bundle()
                val ticker = if (hasPercent) "UMD+ $percent%" else "UMD+"
                val focusParam = JSONObject().apply {
                    put("protocol", 1)
                    put("ticker", ticker)
                    put("enableFloat", false)
                    put("updatable", true)
                    put(
                        "baseInfo",
                        JSONObject().apply {
                            put("type", 1)
                            put("title", "UMD+")
                            put("content", text)
                        },
                    )
                    if (hasPercent) {
                        put(
                            "progressInfo",
                            JSONObject().apply {
                                put("progress", percent)
                                put("colorProgress", "#0D84FF")
                            },
                        )
                    }
                }
                extras.putString("miui.focus.ticker", ticker)
                extras.putString("miui.focus.param", focusParam.toString())
                builder.addExtras(extras)
            }

            return builder.build()
        }

        private fun isHyperOsDevice(): Boolean = try {
            val props = Class.forName("android.os.SystemProperties")
            val get = props.getMethod("get", String::class.java, String::class.java)
            val miOs = (get.invoke(null, "ro.mi.os.version.name", "") as? String).orEmpty()
            miOs.isNotBlank()
        } catch (ignored: Exception) {
            false
        }
    }
}
