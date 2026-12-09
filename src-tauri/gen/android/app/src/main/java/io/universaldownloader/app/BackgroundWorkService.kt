package io.universaldownloader.app

import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.content.ContextCompat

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
        val notification = HyperIslandNotifications.buildProgress(this, payloadFrom(intent))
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
        HyperIslandNotifications.resetLiveSession()
        super.onDestroy()
    }

    companion object {
        const val NOTIFICATION_ID = 7310
        private const val EXTRA_DOWNLOADS = "downloads"
        private const val EXTRA_CONVERSIONS = "conversions"
        private const val EXTRA_LANGUAGE = "language"
        private const val EXTRA_PERCENT = "percent"
        private const val EXTRA_HYPER_ISLAND = "hyperIsland"
        private const val EXTRA_TITLE = "title"
        private const val EXTRA_SPEED_BPS = "speedBps"
        private const val EXTRA_ETA_SEC = "etaSec"
        private const val EXTRA_TASK_ID = "taskId"
        private const val EXTRA_TASK_KIND = "taskKind"
        private const val EXTRA_ACCENT_COLOR = "accentColor"
        private const val EXTRA_WAITING = "waiting"
        private const val EXTRA_THUMBNAIL_URL = "thumbnailUrl"

        @Volatile
        private var running = false

        fun update(
            context: Context,
            downloads: Int,
            conversions: Int,
            language: String,
            percent: Int = -1,
            hyperIsland: Boolean = false,
            title: String = "",
            speedBps: Long = 0L,
            etaSec: Long = -1L,
            taskId: String = "",
            taskKind: String = "download",
            accentColor: String = "#FF8A4C",
            waiting: Int = 0,
            thumbnailUrl: String = "",
        ) {
            HyperIslandNotifications.dismissPaused(context)
            val intent = Intent(context, BackgroundWorkService::class.java)
                .putExtra(EXTRA_DOWNLOADS, downloads)
                .putExtra(EXTRA_CONVERSIONS, conversions)
                .putExtra(EXTRA_LANGUAGE, language)
                .putExtra(EXTRA_PERCENT, percent)
                .putExtra(EXTRA_HYPER_ISLAND, hyperIsland)
                .putExtra(EXTRA_TITLE, title)
                .putExtra(EXTRA_SPEED_BPS, speedBps)
                .putExtra(EXTRA_ETA_SEC, etaSec)
                .putExtra(EXTRA_TASK_ID, taskId)
                .putExtra(EXTRA_TASK_KIND, taskKind)
                .putExtra(EXTRA_ACCENT_COLOR, accentColor)
                .putExtra(EXTRA_WAITING, waiting)
                .putExtra(EXTRA_THUMBNAIL_URL, thumbnailUrl)

            if (running) {
                val manager = context.getSystemService(NotificationManager::class.java)
                manager.notify(NOTIFICATION_ID, HyperIslandNotifications.buildProgress(context, payloadFrom(intent)))
            } else {
                ContextCompat.startForegroundService(context, intent)
            }
        }

        fun stop(context: Context) {
            HyperIslandNotifications.resetLiveSession()
            context.stopService(Intent(context, BackgroundWorkService::class.java))
        }

        private fun payloadFrom(intent: Intent?): HyperIslandNotifications.ProgressPayload =
            HyperIslandNotifications.ProgressPayload(
                downloads = intent?.getIntExtra(EXTRA_DOWNLOADS, 0) ?: 0,
                conversions = intent?.getIntExtra(EXTRA_CONVERSIONS, 0) ?: 0,
                language = intent?.getStringExtra(EXTRA_LANGUAGE) ?: "en",
                percent = intent?.getIntExtra(EXTRA_PERCENT, -1) ?: -1,
                hyperIsland = intent?.getBooleanExtra(EXTRA_HYPER_ISLAND, false) ?: false,
                title = intent?.getStringExtra(EXTRA_TITLE).orEmpty(),
                speedBps = intent?.getLongExtra(EXTRA_SPEED_BPS, 0L) ?: 0L,
                etaSec = intent?.getLongExtra(EXTRA_ETA_SEC, -1L) ?: -1L,
                taskId = intent?.getStringExtra(EXTRA_TASK_ID).orEmpty(),
                taskKind = intent?.getStringExtra(EXTRA_TASK_KIND) ?: "download",
                accentColor = intent?.getStringExtra(EXTRA_ACCENT_COLOR) ?: "#FF8A4C",
                waiting = intent?.getIntExtra(EXTRA_WAITING, 0) ?: 0,
                thumbnailUrl = intent?.getStringExtra(EXTRA_THUMBNAIL_URL).orEmpty(),
            )
    }
}
