package io.universaldownloader.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Bundle
import androidx.annotation.RequiresApi
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.core.graphics.drawable.IconCompat
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.util.Locale
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

object HyperIslandNotifications {
    private const val LIVE_CHANNEL_ID = "live-work"
    private const val EVENTS_CHANNEL_ID = "download-events"
    private const val PAUSED_NOTIFICATION_ID = 7311
    private const val EVENT_BASE_ID = 7400
    private const val COLOR_SUCCESS = "#30D158"
    private const val COLOR_ERROR = "#FF453A"

    private val eventSeq = AtomicInteger(0)

    // Pinned per session so progress ticks don't reclaim the primary island slot.
    @Volatile private var liveSessionWhenMs: Long = 0L

    fun resetLiveSession() {
        liveSessionWhenMs = 0L
    }

    data class ProgressPayload(
        val downloads: Int,
        val conversions: Int,
        val language: String,
        val percent: Int,
        val hyperIsland: Boolean,
        val title: String,
        val speedBps: Long,
        val etaSec: Long,
        val taskId: String,
        val taskKind: String,
        val accentColor: String,
        /** Of [downloads], those waiting for their turn. */
        val waiting: Int,
        val thumbnailUrl: String,
    )

    data class EventPayload(
        val kind: String,
        val title: String,
        val body: String,
        val shortText: String,
        val filePath: String?,
        val language: String,
        val accentColor: String,
        val hyperIsland: Boolean,
    )

    fun buildProgress(context: Context, payload: ProgressPayload): Notification {
        val turkish = payload.language == "tr"
        ensureChannels(context, turkish)

        val hasPercent = payload.percent in 0..100
        val accentHex = sanitizeHex(payload.accentColor, "#FF8A4C")
        val accentInt = Color.parseColor(accentHex)
        val heading = formatHeading(payload, turkish)
        val summary = formatSummary(payload, turkish)
        val shortChip = if (hasPercent) "${payload.percent}%" else "UMD+"
        val open = openAppIntent(context)
        val sessionWhenMs = liveSessionWhenMs.takeIf { it > 0L }
            ?: System.currentTimeMillis().also { liveSessionWhenMs = it }
        val ring = ringIcon(context, payload.percent)
        val picture = Covers.get(payload.thumbnailUrl) ?: renderBadgeBitmap(accentInt, BadgeGlyph.DOWNLOAD)

        val canPause = payload.downloads > 0 && payload.taskKind != "conversion" && payload.taskKind != "export"
        val pauseLabel = if (turkish) "Duraklat" else "Pause"
        val cancelLabel = if (turkish) "İptal" else "Cancel"
        val pauseIntent = NotificationActionReceiver.actionIntent(
            context,
            NotificationActionReceiver.ACTION_PAUSE,
            payload.taskId,
            payload.taskKind,
            requestCode = 101,
        )
        val cancelIntent = NotificationActionReceiver.actionIntent(
            context,
            NotificationActionReceiver.ACTION_CANCEL,
            payload.taskId,
            payload.taskKind,
            requestCode = 102,
        )

        val focusExtras = if (payload.hyperIsland || isHyperOsDevice()) {
            buildFocusProgressExtras(
                title = heading,
                content = summary,
                shortChip = shortChip,
                percent = payload.percent,
                accentHex = accentHex,
                accentInt = accentInt,
            )
        } else {
            null
        }

        if (Build.VERSION.SDK_INT >= 36) {
            return buildApi36Progress(
                context = context,
                heading = heading,
                summary = summary,
                shortChip = shortChip,
                percent = payload.percent,
                accentInt = accentInt,
                ring = ring,
                picture = picture,
                open = open,
                sessionWhenMs = sessionWhenMs,
                canPause = canPause,
                pauseLabel = pauseLabel,
                pauseIntent = pauseIntent,
                cancelLabel = cancelLabel,
                cancelIntent = cancelIntent,
                focusExtras = focusExtras,
            )
        }

        val compat = NotificationCompat.Builder(context, LIVE_CHANNEL_ID)
            .setSmallIcon(IconCompat.createWithBitmap(ring))
            .setLargeIcon(picture)
            .setContentTitle(heading)
            .setContentText(summary)
            .setContentIntent(open)
            .setColor(accentInt)
            .setWhen(sessionWhenMs)
            .setShowWhen(false)
            .setSortKey("z_umd_progress")
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setProgress(if (hasPercent) 100 else 0, if (hasPercent) payload.percent else 0, !hasPercent)

        if (canPause) {
            compat.addAction(0, pauseLabel, pauseIntent)
        }
        compat.addAction(0, cancelLabel, cancelIntent)
        focusExtras?.let { compat.addExtras(it) }
        return compat.build()
    }

    @RequiresApi(36)
    private fun buildApi36Progress(
        context: Context,
        heading: String,
        summary: String,
        shortChip: String,
        percent: Int,
        accentInt: Int,
        ring: Bitmap,
        picture: Bitmap,
        open: PendingIntent,
        sessionWhenMs: Long,
        canPause: Boolean,
        pauseLabel: String,
        pauseIntent: PendingIntent,
        cancelLabel: String,
        cancelIntent: PendingIntent,
        focusExtras: Bundle?,
    ): Notification {
        val hasPercent = percent in 0..100
        // HyperOS 3 falls back to contentTitle and widens the pill when shortCriticalText is omitted.
        val builder = Notification.Builder(context, LIVE_CHANNEL_ID)
            .setSmallIcon(Icon.createWithBitmap(ring))
            .setShortCriticalText(shortChip)
            .setContentTitle(heading)
            .setContentText(summary)
            .setContentIntent(open)
            .setColor(accentInt)
            .setWhen(sessionWhenMs)
            .setShowWhen(false)
            .setSortKey("z_umd_progress")
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(Notification.CATEGORY_PROGRESS)
            .setLargeIcon(picture)

        val style = Notification.ProgressStyle()
            .setStyledByProgress(true)
            .setProgressIndeterminate(!hasPercent)
            .addProgressSegment(Notification.ProgressStyle.Segment(100).setColor(accentInt))
        if (hasPercent) {
            style.setProgress(percent)
        }
        builder.setStyle(style)

        if (canPause) {
            builder.addAction(Notification.Action.Builder(null, pauseLabel, pauseIntent).build())
        }
        builder.addAction(Notification.Action.Builder(null, cancelLabel, cancelIntent).build())

        val extras = Bundle().apply {
            putBoolean("android.requestPromotedOngoing", true)
            focusExtras?.let { putAll(it) }
        }
        builder.addExtras(extras)
        return builder.build()
    }

    fun postPaused(
        context: Context,
        title: String,
        taskId: String,
        language: String,
        accentColor: String,
        hyperIsland: Boolean,
    ) {
        val turkish = language == "tr"
        ensureChannels(context, turkish)

        val accentHex = sanitizeHex(accentColor, "#FF8A4C")
        val accentInt = Color.parseColor(accentHex)
        val heading = title.trim().ifEmpty { "UMD+" }
        val body = if (turkish) "Duraklatıldı" else "Paused"
        val resumeLabel = if (turkish) "Sürdür" else "Resume"
        val cancelLabel = if (turkish) "İptal" else "Cancel"

        val builder = NotificationCompat.Builder(context, EVENTS_CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_mark)
            .setLargeIcon(renderBadgeBitmap(accentInt, BadgeGlyph.DOWNLOAD))
            .setContentTitle(heading)
            .setContentText(body)
            .setContentIntent(openAppIntent(context))
            .setColor(accentInt)
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .addAction(
                0,
                resumeLabel,
                NotificationActionReceiver.actionIntent(
                    context,
                    NotificationActionReceiver.ACTION_RESUME,
                    taskId,
                    "download",
                    requestCode = 103,
                ),
            )
            .addAction(
                0,
                cancelLabel,
                NotificationActionReceiver.actionIntent(
                    context,
                    NotificationActionReceiver.ACTION_CANCEL,
                    taskId,
                    "download",
                    requestCode = 104,
                ),
            )

        if (hyperIsland || isHyperOsDevice()) {
            builder.addExtras(
                buildFocusEventExtras(
                    title = heading,
                    content = body,
                    shortChip = body,
                    colorHex = accentHex,
                    colorInt = accentInt,
                    glyph = BadgeGlyph.DOWNLOAD,
                    timeoutMs = 5000,
                ),
            )
        }

        context.getSystemService(NotificationManager::class.java)
            .notify(PAUSED_NOTIFICATION_ID, builder.build())
    }

    fun dismissPaused(context: Context) {
        context.getSystemService(NotificationManager::class.java).cancel(PAUSED_NOTIFICATION_ID)
    }

    fun postEvent(context: Context, payload: EventPayload) {
        val turkish = payload.language == "tr"
        ensureChannels(context, turkish)

        val (colorHex, glyph) = when (payload.kind) {
            "complete" -> COLOR_SUCCESS to BadgeGlyph.DONE
            "error" -> COLOR_ERROR to BadgeGlyph.ERROR
            "subscription" -> sanitizeHex(payload.accentColor, "#FF8A4C") to BadgeGlyph.SUBSCRIPTION
            else -> sanitizeHex(payload.accentColor, "#FF8A4C") to BadgeGlyph.DOWNLOAD
        }
        val colorInt = Color.parseColor(colorHex)
        val shortChip = payload.shortText.ifBlank {
            when (payload.kind) {
                "complete" -> if (turkish) "Bitti" else "Done"
                "error" -> if (turkish) "Hata" else "Failed"
                else -> "UMD+"
            }
        }
        val id = EVENT_BASE_ID + (eventSeq.getAndIncrement() % 32)
        val filePath = payload.filePath?.takeIf { it.isNotBlank() }
        val openLabel = if (turkish) "Aç" else "Open"
        val shareLabel = if (turkish) "Paylaş" else "Share"

        val builder = NotificationCompat.Builder(context, EVENTS_CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_mark)
            .setLargeIcon(renderBadgeBitmap(colorInt, glyph))
            .setContentTitle(payload.title)
            .setContentText(payload.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(payload.body))
            .setContentIntent(openAppIntent(context))
            .setColor(colorInt)
            .setAutoCancel(true)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)

        if (payload.kind == "complete" && filePath != null) {
            builder.addAction(
                0,
                openLabel,
                NotificationActionReceiver.fileIntent(
                    context,
                    NotificationActionReceiver.ACTION_OPEN_FILE,
                    filePath,
                    id,
                    requestCode = id * 2,
                ),
            )
            builder.addAction(
                0,
                shareLabel,
                NotificationActionReceiver.fileIntent(
                    context,
                    NotificationActionReceiver.ACTION_SHARE_FILE,
                    filePath,
                    id,
                    requestCode = id * 2 + 1,
                ),
            )
        }

        if (payload.hyperIsland || isHyperOsDevice()) {
            builder.addExtras(
                buildFocusEventExtras(
                    title = payload.title,
                    content = payload.body,
                    shortChip = shortChip,
                    colorHex = colorHex,
                    colorInt = colorInt,
                    glyph = glyph,
                    timeoutMs = if (payload.kind == "error") 6000 else 5000,
                ),
            )
        }

        context.getSystemService(NotificationManager::class.java).notify(id, builder.build())
    }

    private fun ensureChannels(context: Context, turkish: Boolean) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = context.getSystemService(NotificationManager::class.java)

        // Android 16 only promotes Live Updates from IMPORTANCE_DEFAULT+ channels; silence keeps updates quiet.
        val liveName = if (turkish) "Canlı indirme ilerlemesi" else "Live download progress"
        val liveChannel = NotificationChannel(LIVE_CHANNEL_ID, liveName, NotificationManager.IMPORTANCE_DEFAULT).apply {
            setSound(null, null)
            enableVibration(false)
            setShowBadge(false)
        }
        manager.createNotificationChannel(liveChannel)

        val eventName = if (turkish) "İndirme bildirimleri" else "Download alerts"
        val eventChannel = NotificationChannel(EVENTS_CHANNEL_ID, eventName, NotificationManager.IMPORTANCE_DEFAULT)
        manager.createNotificationChannel(eventChannel)
    }

    private fun buildFocusProgressExtras(
        title: String,
        content: String,
        shortChip: String,
        percent: Int,
        accentHex: String,
        accentInt: Int,
    ): Bundle {
        val hasPercent = percent in 0..100
        val picKey = "miui.focus.pic_app"
        val ringProgress = if (hasPercent) percent else 0

        val paramV2 = JSONObject().apply {
            put("protocol", 1)
            put("business", "umd_download")
            put("ticker", if (hasPercent) "UMD+ $percent%" else "UMD+")
            put("tickerPic", picKey)
            put("enableFloat", false)
            put("updatable", true)
            put("aodTitle", title)
            put(
                "param_island",
                JSONObject().apply {
                    // 2 = secondary/icon slot; islandOrder=false yields the primary pill to media or calls.
                    put("islandProperty", 2)
                    put("islandOrder", false)
                    put("dismissIsland", false)
                    put("highlightColor", accentHex)
                    put(
                        "bigIslandArea",
                        JSONObject().apply {
                            put(
                                "imageTextInfoLeft",
                                JSONObject().apply {
                                    put("type", 1)
                                    put("picInfo", JSONObject().put("type", 1).put("pic", picKey))
                                    put("textInfo", JSONObject().put("title", title).put("showHighlightColor", false))
                                },
                            )
                            put(
                                "progressTextInfo",
                                JSONObject().apply {
                                    put(
                                        "progressInfo",
                                        JSONObject().apply {
                                            put("progress", ringProgress)
                                            put("colorReach", accentHex)
                                            put("colorUnReach", "#33FFFFFF")
                                            put("isCCW", false)
                                        },
                                    )
                                    put("textInfo", JSONObject().put("title", shortChip).put("showHighlightColor", true))
                                },
                            )
                        },
                    )
                    put(
                        "smallIslandArea",
                        JSONObject().apply {
                            put(
                                "combinePicInfo",
                                JSONObject().apply {
                                    put("picInfo", JSONObject().put("type", 1).put("pic", picKey))
                                    put(
                                        "progressInfo",
                                        JSONObject().apply {
                                            put("progress", ringProgress)
                                            put("colorReach", accentHex)
                                            put("colorUnReach", "#33FFFFFF")
                                            put("isCCW", false)
                                        },
                                    )
                                },
                            )
                        },
                    )
                },
            )
            put(
                "baseInfo",
                JSONObject().apply {
                    put("type", 1)
                    put("title", title)
                    put("content", content)
                    if (hasPercent) put("subContent", "$percent%")
                },
            )
            put("picInfo", JSONObject().put("type", 1).put("pic", picKey))
            if (hasPercent) {
                put(
                    "progressInfo",
                    JSONObject().apply {
                        put("progress", percent)
                        put("colorProgress", accentHex)
                    },
                )
            }
        }

        // Carry both param_v2 (HyperOS 2/3 HyperIsland) and top-level v1 keys for older Focus renderers.
        val root = JSONObject().apply {
            put("param_v2", paramV2)
            put("protocol", 1)
            put("ticker", if (hasPercent) "UMD+ $percent%" else "UMD+")
            put("enableFloat", false)
            put("updatable", true)
            put("baseInfo", JSONObject().put("type", 1).put("title", title).put("content", content))
            if (hasPercent) {
                put("progressInfo", JSONObject().put("progress", percent).put("colorProgress", accentHex))
            }
        }

        val pics = Bundle().apply {
            putParcelable(picKey, Icon.createWithBitmap(renderBadgeBitmap(accentInt, BadgeGlyph.DOWNLOAD)))
        }
        return Bundle().apply {
            putString("miui.focus.ticker", if (hasPercent) "UMD+ $percent%" else "UMD+")
            putString("miui.focus.param", root.toString())
            putBundle("miui.focus.pics", pics)
        }
    }

    private fun buildFocusEventExtras(
        title: String,
        content: String,
        shortChip: String,
        colorHex: String,
        colorInt: Int,
        glyph: BadgeGlyph,
        timeoutMs: Int,
    ): Bundle {
        val picKey = "miui.focus.pic_event"
        val paramV2 = JSONObject().apply {
            put("protocol", 1)
            put("business", "umd_event")
            put("ticker", "$title · $shortChip")
            put("tickerPic", picKey)
            put("enableFloat", true)
            put("updatable", false)
            put("timeout", timeoutMs)
            put(
                "param_island",
                JSONObject().apply {
                    put("islandProperty", 1)
                    put("islandOrder", true)
                    put("dismissIsland", false)
                    put("highlightColor", colorHex)
                    put(
                        "bigIslandArea",
                        JSONObject().apply {
                            put(
                                "imageTextInfoLeft",
                                JSONObject().apply {
                                    put("type", 1)
                                    put("picInfo", JSONObject().put("type", 1).put("pic", picKey))
                                    put("textInfo", JSONObject().put("title", title).put("showHighlightColor", false))
                                },
                            )
                            put(
                                "textInfoRight",
                                JSONObject().put("title", shortChip).put("showHighlightColor", true),
                            )
                        },
                    )
                    put(
                        "smallIslandArea",
                        JSONObject().put("picInfo", JSONObject().put("type", 1).put("pic", picKey)),
                    )
                },
            )
            put("baseInfo", JSONObject().put("type", 1).put("title", title).put("content", content))
            put("picInfo", JSONObject().put("type", 1).put("pic", picKey))
        }

        val root = JSONObject().apply {
            put("param_v2", paramV2)
            put("protocol", 1)
            put("ticker", "$title · $shortChip")
            put("enableFloat", true)
            put("baseInfo", JSONObject().put("type", 1).put("title", title).put("content", content))
        }

        val pics = Bundle().apply {
            putParcelable(picKey, Icon.createWithBitmap(renderBadgeBitmap(colorInt, glyph)))
        }
        return Bundle().apply {
            putString("miui.focus.ticker", "$title · $shortChip")
            putString("miui.focus.param", root.toString())
            putBundle("miui.focus.pics", pics)
        }
    }

    /**
     * One piece of work is named after itself. Several are counted, with
     * those still waiting their turn told apart, and the one at the front
     * named underneath.
     */
    private fun formatHeading(payload: ProgressPayload, turkish: Boolean): String {
        val title = payload.title.trim().ifEmpty { "UMD+" }
        if (payload.downloads + payload.conversions <= 1) return title
        val parts = mutableListOf<String>()
        val running = (payload.downloads - payload.waiting).coerceAtLeast(0)
        if (payload.downloads > 0) {
            parts.add(
                when {
                    payload.waiting > 0 && running > 0 ->
                        if (turkish) "$running indiriliyor, ${payload.waiting} sırada"
                        else "$running downloading, ${payload.waiting} queued"
                    turkish -> "${payload.downloads} indirme"
                    payload.downloads == 1 -> "1 download"
                    else -> "${payload.downloads} downloads"
                },
            )
        }
        if (payload.conversions > 0) {
            parts.add(
                if (turkish) "${payload.conversions} dönüştürme"
                else if (payload.conversions == 1) "1 conversion"
                else "${payload.conversions} conversions",
            )
        }
        return parts.joinToString(" · ")
    }

    private fun formatSummary(payload: ProgressPayload, turkish: Boolean): String {
        val segments = mutableListOf<String>()
        val others = payload.downloads + payload.conversions - 1
        if (others > 0 && payload.title.isNotBlank()) {
            segments.add("${payload.title.trim()}, +$others")
        }
        if (payload.speedBps > 0L) {
            segments.add(formatSpeed(payload.speedBps))
        }
        if (payload.etaSec > 0L) {
            segments.add(formatEta(payload.etaSec, turkish))
        }
        return segments.joinToString(" · ").ifEmpty {
            if (turkish) "Sürüyor" else "In progress"
        }
    }

    private fun formatSpeed(bps: Long): String {
        val kb = bps / 1024.0
        return when {
            kb >= 1024.0 -> String.format(Locale.US, "%.1f MB/s", kb / 1024.0)
            kb >= 1.0 -> String.format(Locale.US, "%.0f KB/s", kb)
            else -> "$bps B/s"
        }
    }

    private fun formatEta(seconds: Long, turkish: Boolean): String = when {
        seconds >= 3600L -> {
            val h = seconds / 3600L
            val m = (seconds % 3600L) / 60L
            if (turkish) "${h} sa ${m} dk" else "${h}h ${m}m"
        }
        seconds >= 60L -> {
            val m = seconds / 60L
            val s = seconds % 60L
            if (turkish) "${m} dk ${s} sn" else "${m}m ${s}s"
        }
        else -> if (turkish) "$seconds sn" else "${seconds}s"
    }

    private fun openAppIntent(context: Context): PendingIntent = PendingIntent.getActivity(
        context,
        0,
        Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    private fun sanitizeHex(value: String, fallback: String): String = try {
        Color.parseColor(value)
        value
    } catch (ignored: Exception) {
        fallback
    }

    private fun isHyperOsDevice(): Boolean = try {
        val props = Class.forName("android.os.SystemProperties")
        val get = props.getMethod("get", String::class.java, String::class.java)
        val miOs = (get.invoke(null, "ro.mi.os.version.name", "") as? String).orEmpty()
        miOs.isNotBlank()
    } catch (ignored: Exception) {
        false
    }

    private const val RING_PX = 96
    private var ringCache: Pair<Int, Bitmap>? = null

    /**
     * The status-bar mark with the progress drawn round it. The system paints
     * a small icon in one colour from its alpha, so the ring's track is the
     * mark's colour at low alpha and the filled arc at full; the mark itself
     * shrinks to sit inside. Without a percentage it is the plain mark.
     */
    private fun ringIcon(context: Context, percent: Int): Bitmap {
        val key = if (percent in 0..100) percent else -1
        ringCache?.let { (cached, bitmap) -> if (cached == key) return bitmap }

        val bitmap = Bitmap.createBitmap(RING_PX, RING_PX, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val mark = ContextCompat.getDrawable(context, R.drawable.ic_stat_mark)
        if (key < 0) {
            mark?.setBounds(0, 0, RING_PX, RING_PX)
            mark?.draw(canvas)
        } else {
            val stroke = RING_PX * 0.09f
            val box = RectF(stroke / 2, stroke / 2, RING_PX - stroke / 2, RING_PX - stroke / 2)
            val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
                style = Paint.Style.STROKE
                strokeWidth = stroke
                strokeCap = Paint.Cap.ROUND
                color = Color.WHITE
            }
            paint.alpha = 0x55
            canvas.drawOval(box, paint)
            paint.alpha = 0xFF
            canvas.drawArc(box, -90f, 360f * key / 100f, false, paint)
            val inset = (RING_PX * 0.24f).toInt()
            mark?.setBounds(inset, inset, RING_PX - inset, RING_PX - inset)
            mark?.draw(canvas)
        }
        ringCache = key to bitmap
        return bitmap
    }

    /**
     * The picture of what is downloading, fetched once in the background. Until
     * it is here the notification keeps its badge, and the next progress
     * update -- under a second away -- picks it up.
     */
    private object Covers {
        private const val MAX_BYTES = 4 * 1024 * 1024
        private const val SIDE_PX = 256
        private val fetcher = Executors.newSingleThreadExecutor()

        @Volatile private var url: String = ""
        @Volatile private var bitmap: Bitmap? = null
        @Volatile private var pending: String = ""

        fun get(address: String): Bitmap? {
            if (address.isBlank() || !address.startsWith("http")) return null
            if (address == url) return bitmap
            if (address != pending) {
                pending = address
                fetcher.execute { url = address; bitmap = fetch(address) }
            }
            return null
        }

        private fun fetch(address: String): Bitmap? {
            return try {
                val connection = URL(address).openConnection() as HttpURLConnection
                connection.connectTimeout = 5000
                connection.readTimeout = 5000
                try {
                    val bytes = connection.inputStream.use { stream ->
                        val buffer = java.io.ByteArrayOutputStream()
                        val chunk = ByteArray(16 * 1024)
                        var tooLarge = false
                        while (true) {
                            val read = stream.read(chunk)
                            if (read < 0) break
                            buffer.write(chunk, 0, read)
                            if (buffer.size() > MAX_BYTES) {
                                tooLarge = true
                                break
                            }
                        }
                        if (tooLarge) null else buffer.toByteArray()
                    }
                    bytes?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }?.let(::squareCrop)
                } finally {
                    connection.disconnect()
                }
            } catch (ignored: Exception) {
                null
            }
        }

        // A video's 16:9 frame, cut to the square a large icon is shown in.
        private fun squareCrop(source: Bitmap): Bitmap {
            val side = minOf(source.width, source.height)
            val square = Bitmap.createBitmap(source, (source.width - side) / 2, (source.height - side) / 2, side, side)
            return Bitmap.createScaledBitmap(square, SIDE_PX, SIDE_PX, true)
        }
    }

    private enum class BadgeGlyph { DOWNLOAD, DONE, ERROR, SUBSCRIPTION }

    private fun renderBadgeBitmap(accentColor: Int, glyph: BadgeGlyph): Bitmap {
        val size = 96
        val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)

        val bgPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = accentColor }
        canvas.drawRoundRect(RectF(4f, 4f, size - 4f, size - 4f), 24f, 24f, bgPaint)

        val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.WHITE
            style = Paint.Style.STROKE
            strokeWidth = 7.5f
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }
        val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.WHITE }

        when (glyph) {
            BadgeGlyph.DOWNLOAD -> {
                canvas.drawLine(48f, 26f, 48f, 58f, stroke)
                val arrow = Path().apply {
                    moveTo(35f, 46f)
                    lineTo(48f, 59f)
                    lineTo(61f, 46f)
                }
                canvas.drawPath(arrow, stroke)
                canvas.drawLine(30f, 70f, 66f, 70f, stroke)
            }
            BadgeGlyph.DONE -> {
                val check = Path().apply {
                    moveTo(30f, 50f)
                    lineTo(43f, 63f)
                    lineTo(67f, 35f)
                }
                canvas.drawPath(check, stroke)
            }
            BadgeGlyph.ERROR -> {
                canvas.drawLine(48f, 28f, 48f, 54f, stroke)
                canvas.drawCircle(48f, 67f, 4.5f, fill)
            }
            BadgeGlyph.SUBSCRIPTION -> {
                canvas.drawArc(RectF(31f, 27f, 65f, 63f), 180f, 180f, false, stroke)
                canvas.drawLine(31f, 45f, 31f, 60f, stroke)
                canvas.drawLine(65f, 45f, 65f, 60f, stroke)
                canvas.drawLine(26f, 60f, 70f, 60f, stroke)
                canvas.drawCircle(48f, 70f, 4f, fill)
            }
        }
        return bitmap
    }
}
