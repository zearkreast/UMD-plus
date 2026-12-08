package io.universaldownloader.app

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.io.File
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicReference

object NotificationActionBus {
    private val pending = ConcurrentLinkedQueue<JSObject>()
    private val waiter = AtomicReference<Invoke?>(null)

    fun emit(action: String, taskId: String, taskKind: String) {
        val payload = JSObject().apply {
            put("action", action)
            put("taskId", taskId)
            put("taskKind", taskKind)
        }
        val invoke = waiter.getAndSet(null)
        if (invoke != null) {
            invoke.resolve(payload)
        } else {
            pending.offer(payload)
        }
    }

    fun awaitNext(invoke: Invoke) {
        val queued = pending.poll()
        if (queued != null) {
            invoke.resolve(queued)
            return
        }
        waiter.set(invoke)
        val raced = pending.poll()
        if (raced != null) {
            waiter.getAndSet(null)?.resolve(raced)
        }
    }
}

class NotificationActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            ACTION_PAUSE, ACTION_RESUME, ACTION_CANCEL -> {
                val action = when (intent.action) {
                    ACTION_PAUSE -> "pause"
                    ACTION_RESUME -> "resume"
                    else -> "cancel"
                }
                if (action != "pause") {
                    HyperIslandNotifications.dismissPaused(context)
                }
                NotificationActionBus.emit(
                    action = action,
                    taskId = intent.getStringExtra(EXTRA_TASK_ID).orEmpty(),
                    taskKind = intent.getStringExtra(EXTRA_TASK_KIND) ?: "download",
                )
            }
            ACTION_OPEN_FILE -> handleFile(context, intent, share = false)
            ACTION_SHARE_FILE -> handleFile(context, intent, share = true)
        }
    }

    private fun handleFile(context: Context, intent: Intent, share: Boolean) {
        val path = intent.getStringExtra(EXTRA_FILE_PATH) ?: return
        val notificationId = intent.getIntExtra(EXTRA_NOTIFICATION_ID, -1)
        if (notificationId >= 0) {
            context.getSystemService(NotificationManager::class.java).cancel(notificationId)
        }
        val file = File(path)
        if (!file.isFile) return
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "*/*"
        val launch = if (share) {
            val send = Intent(Intent.ACTION_SEND)
                .setType(mime)
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            send.clipData = ClipData.newUri(context.contentResolver, file.name, uri)
            Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        } else {
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(uri, mime)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        try {
            context.startActivity(launch)
        } catch (ignored: Exception) {
        }
    }

    companion object {
        const val ACTION_PAUSE = "io.universaldownloader.app.ACTION_PAUSE"
        const val ACTION_RESUME = "io.universaldownloader.app.ACTION_RESUME"
        const val ACTION_CANCEL = "io.universaldownloader.app.ACTION_CANCEL"
        const val ACTION_OPEN_FILE = "io.universaldownloader.app.ACTION_OPEN_FILE"
        const val ACTION_SHARE_FILE = "io.universaldownloader.app.ACTION_SHARE_FILE"

        private const val EXTRA_TASK_ID = "taskId"
        private const val EXTRA_TASK_KIND = "taskKind"
        private const val EXTRA_FILE_PATH = "filePath"
        private const val EXTRA_NOTIFICATION_ID = "notificationId"

        fun actionIntent(
            context: Context,
            action: String,
            taskId: String,
            taskKind: String,
            requestCode: Int,
        ): PendingIntent = PendingIntent.getBroadcast(
            context,
            requestCode,
            Intent(context, NotificationActionReceiver::class.java)
                .setAction(action)
                .putExtra(EXTRA_TASK_ID, taskId)
                .putExtra(EXTRA_TASK_KIND, taskKind),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

        fun fileIntent(
            context: Context,
            action: String,
            filePath: String,
            notificationId: Int,
            requestCode: Int,
        ): PendingIntent = PendingIntent.getBroadcast(
            context,
            requestCode,
            Intent(context, NotificationActionReceiver::class.java)
                .setAction(action)
                .putExtra(EXTRA_FILE_PATH, filePath)
                .putExtra(EXTRA_NOTIFICATION_ID, notificationId),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }
}
