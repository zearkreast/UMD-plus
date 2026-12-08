package io.universaldownloader.app

import android.Manifest
import android.app.Activity
import android.app.DownloadManager
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ComponentName
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Resources
import android.graphics.Color
import android.media.MediaScannerConnection
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.OpenableColumns
import android.provider.Settings
import android.view.HapticFeedbackConstants
import android.webkit.MimeTypeMap
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File

@InvokeArg
class PathArgs {
    lateinit var path: String
}

@InvokeArg
class PackageArgs {
    lateinit var name: String
}

@InvokeArg
class BackgroundWorkArgs {
    var active: Boolean = false
    var downloads: Int = 0
    var conversions: Int = 0
    var language: String = "en"
    var percent: Int = -1
    var hyperIsland: Boolean = false
    var title: String = ""
    var speedBps: Long = 0L
    var etaSec: Long = -1L
    var taskId: String = ""
    var taskKind: String = "download"
    var accentColor: String = "#FF8A4C"
    var waiting: Int = 0
    var thumbnailUrl: String = ""
}

@InvokeArg
class NotifyEventArgs {
    var kind: String = "info"
    var title: String = ""
    var body: String = ""
    var shortText: String = ""
    var filePath: String? = null
    var language: String = "en"
    var accentColor: String = "#FF8A4C"
    var hyperIsland: Boolean = false
}

@InvokeArg
class PausedNoticeArgs {
    var title: String = ""
    var taskId: String = ""
    var language: String = "en"
    var accentColor: String = "#FF8A4C"
    var hyperIsland: Boolean = false
}

@InvokeArg
class SystemBarsArgs {
    var dark: Boolean = true
    var color: String? = null
}

@InvokeArg
class HapticArgs {
    var kind: String = "tick"
}

@InvokeArg
class PortraitLockArgs {
    var locked: Boolean = false
}

@InvokeArg
class PickArgs {
    var images: Boolean = false
}

@InvokeArg
class AppIconArgs {
    var icon: String = "default"
    var black: Boolean = false
}

/**
 * The Android half of `src-tauri/src/android.rs`: everything the Rust core
 * needs that only the OS can answer or do.
 */
@TauriPlugin
class BridgePlugin(private val activity: Activity) : Plugin(activity) {
    private var webView: WebView? = null

    /**
     * A link shared from another app, or a `umdplus://transfer` code opened
     * from the camera, held until the interface asks for it.
     */
    @Volatile
    private var sharedText: String? = null

    private var askedForNotifications = false

    override fun load(webView: WebView) {
        this.webView = webView
        MediaStreamClient.install(webView)
        if ((activity as? MainActivity)?.hasUnconsumedIntent() != false) {
            receive(activity.intent)
        }
        requestLegacyStorage()
    }

    override fun onNewIntent(intent: Intent) {
        if (receive(intent)) {
            // The page asks for the text itself; this only tells it to look.
            webView?.post {
                webView?.evaluateJavascript(
                    "window.dispatchEvent(new Event('ud-shared-text'))",
                    null,
                )
            }
        }
    }

    private fun receive(intent: Intent?): Boolean {
        if (intent == null) return false
        // Reopened from Recents, the task's first intent comes back again.
        if ((intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return false
        val text = when (intent.action) {
            Intent.ACTION_SEND -> intent.getStringExtra(Intent.EXTRA_TEXT)
            Intent.ACTION_VIEW -> intent.data?.takeIf { it.scheme == "umdplus" }?.toString()
            else -> null
        } ?: return false
        sharedText = text
        // Consumed: a configuration change re-reads the same intent.
        intent.action = null
        (activity as? MainActivity)?.markIntentConsumed()
        return true
    }

    /** Android 10 and older need the storage permission to write to Downloads. */
    private fun requestLegacyStorage() {
        if (Build.VERSION.SDK_INT > Build.VERSION_CODES.Q) return
        val permission = Manifest.permission.WRITE_EXTERNAL_STORAGE
        if (ContextCompat.checkSelfPermission(activity, permission) != PackageManager.PERMISSION_GRANTED) {
            ActivityCompat.requestPermissions(activity, arrayOf(permission), REQUEST_STORAGE)
        }
    }

    @Command
    fun environment(invoke: Invoke) {
        @Suppress("DEPRECATION")
        val downloads = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
        val result = JSObject()
        result.put("nativeLibraryDir", activity.applicationInfo.nativeLibraryDir)
        result.put("filesDir", activity.filesDir.absolutePath)
        result.put("cacheDir", activity.cacheDir.absolutePath)
        result.put("downloadsDir", downloads.absolutePath)
        invoke.resolve(result)
    }

    /** The editor's picture may be streamed from this file (see MediaStreamClient). */
    @Command
    fun allowMedia(invoke: Invoke) {
        val args = invoke.parseArgs(PathArgs::class.java)
        try {
            MediaStreamClient.allow(args.path)
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "the file could not be opened for preview")
        }
    }

    @Command
    fun takeSharedText(invoke: Invoke) {
        val result = JSObject()
        sharedText?.let { result.put("text", it) }
        sharedText = null
        invoke.resolve(result)
    }

    @Command
    fun setBackgroundWork(invoke: Invoke) {
        val args = invoke.parseArgs(BackgroundWorkArgs::class.java)
        try {
            if (args.active) {
                requestNotifications()
                BackgroundWorkService.update(
                    activity,
                    args.downloads,
                    args.conversions,
                    args.language,
                    args.percent,
                    args.hyperIsland,
                    args.title,
                    args.speedBps,
                    args.etaSec,
                    args.taskId,
                    args.taskKind,
                    args.accentColor,
                    args.waiting,
                    args.thumbnailUrl,
                )
            } else {
                BackgroundWorkService.stop(activity)
            }
            invoke.resolve()
        } catch (ex: Exception) {
            // Starting a foreground service from the background is refused on
            // Android 12+. The work carries on; it is only less protected.
            invoke.reject(ex.message ?: "background work could not be updated")
        }
    }

    @Command
    fun notifyEvent(invoke: Invoke) {
        val args = invoke.parseArgs(NotifyEventArgs::class.java)
        try {
            requestNotifications()
            HyperIslandNotifications.postEvent(
                activity,
                HyperIslandNotifications.EventPayload(
                    kind = args.kind,
                    title = args.title,
                    body = args.body,
                    shortText = args.shortText,
                    filePath = args.filePath,
                    language = args.language,
                    accentColor = args.accentColor,
                    hyperIsland = args.hyperIsland,
                ),
            )
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "notification could not be posted")
        }
    }

    @Command
    fun postPausedNotice(invoke: Invoke) {
        val args = invoke.parseArgs(PausedNoticeArgs::class.java)
        HyperIslandNotifications.postPaused(
            activity,
            title = args.title,
            taskId = args.taskId,
            language = args.language,
            accentColor = args.accentColor,
            hyperIsland = args.hyperIsland,
        )
        invoke.resolve()
    }

    @Command
    fun waitNotificationAction(invoke: Invoke) {
        NotificationActionBus.awaitNext(invoke)
    }

    /** Asked for once, at the moment a notification first has something to say. */
    private fun requestNotifications() {
        if (askedForNotifications || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        askedForNotifications = true
        val permission = Manifest.permission.POST_NOTIFICATIONS
        if (ContextCompat.checkSelfPermission(activity, permission) != PackageManager.PERMISSION_GRANTED) {
            activity.runOnUiThread {
                ActivityCompat.requestPermissions(activity, arrayOf(permission), REQUEST_NOTIFICATIONS)
            }
        }
    }

    @Command
    fun setSystemBarsTheme(invoke: Invoke) {
        val args = invoke.parseArgs(SystemBarsArgs::class.java)
        activity.runOnUiThread {
            val window = activity.window
            // The page pads itself clear of the bars, so what shows behind them
            // is the window, which has to match the page's background.
            val fallback = if (args.dark) "#141211" else "#F7F5F2"
            val background = try {
                Color.parseColor(args.color ?: fallback)
            } catch (ignored: IllegalArgumentException) {
                Color.parseColor(fallback)
            }
            window.decorView.setBackgroundColor(background)
            if (Build.VERSION.SDK_INT in Build.VERSION_CODES.O until Build.VERSION_CODES.Q) {
                @Suppress("DEPRECATION") // from Android 15, which this never reaches
                window.navigationBarColor = background
            }
            val controller = WindowCompat.getInsetsController(window, window.decorView)
            controller.isAppearanceLightStatusBars = !args.dark
            controller.isAppearanceLightNavigationBars = !args.dark
        }
        invoke.resolve()
    }

    @Command
    fun haptic(invoke: Invoke) {
        val args = invoke.parseArgs(HapticArgs::class.java)
        val constant = when (args.kind) {
            "confirm" -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                HapticFeedbackConstants.CONFIRM
            } else {
                HapticFeedbackConstants.VIRTUAL_KEY
            }
            "click" -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                HapticFeedbackConstants.CONTEXT_CLICK
            } else {
                HapticFeedbackConstants.VIRTUAL_KEY
            }
            else -> HapticFeedbackConstants.CLOCK_TICK
        }
        webView?.post { webView?.performHapticFeedback(constant) }
        invoke.resolve()
    }

    @Command
    fun setAppIcon(invoke: Invoke) {
        val args = invoke.parseArgs(AppIconArgs::class.java)
        val icon = args.icon.takeIf { it in LAUNCHER_ICONS } ?: "default"
        val target = launcherAlias(icon, args.black)
        val pm = activity.packageManager
        val pkg = activity.packageName
        val targetComponent = ComponentName(pkg, target)
        if (pm.getComponentEnabledSetting(targetComponent) == PackageManager.COMPONENT_ENABLED_STATE_ENABLED) {
            invoke.resolve()
            return
        }
        // Enable the new alias before disabling the rest so the launcher never sees zero entrypoints.
        pm.setComponentEnabledSetting(
            targetComponent,
            PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
            PackageManager.DONT_KILL_APP,
        )
        for (alias in LAUNCHER_ICONS.flatMap { listOf(launcherAlias(it, false), launcherAlias(it, true)) }) {
            if (alias == target) continue
            pm.setComponentEnabledSetting(
                ComponentName(pkg, alias),
                PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP,
            )
        }
        invoke.resolve()
    }

    @Command
    fun deviceUiHint(invoke: Invoke) {
        val miOs = systemProperty("ro.mi.os.version.name")
        val miui = systemProperty("ro.miui.ui.version.name")
        val oneUi = systemProperty("ro.build.version.oneui")
        val maker = "${Build.MANUFACTURER} ${Build.BRAND}".lowercase()

        var recommended: String? = null
        var osName: String? = null

        if (miOs.isNotEmpty()) {
            recommended = "hyperOs"
            osName = "HyperOS"
        } else if (miui.isNotEmpty() || maker.contains("xiaomi") || maker.contains("redmi") || maker.contains("poco")) {
            recommended = "hyperOs"
            osName = if (miui.isNotEmpty()) "HyperOS" else "Xiaomi"
        } else if (oneUi.isNotEmpty() || maker.contains("samsung")) {
            recommended = "oneUi"
            osName = "One UI"
        }

        val result = JSObject()
        recommended?.let { result.put("recommended", it) }
        osName?.let { result.put("osName", it) }
        result.put("supportsBlur", Build.VERSION.SDK_INT >= Build.VERSION_CODES.S)
        invoke.resolve(result)
    }

    private fun systemProperty(key: String): String = try {
        val props = Class.forName("android.os.SystemProperties")
        val get = props.getMethod("get", String::class.java, String::class.java)
        (get.invoke(null, key, "") as? String)?.trim().orEmpty()
    } catch (ignored: Exception) {
        ""
    }

    /**
     * Hold the screen upright while the first-run film plays, which is drawn
     * for a phone held that way; turned sideways it shrinks to a strip. Only a
     * phone is held: a tablet's landscape is wide enough for the film, and
     * Android 16 ignores the request on one anyway. The manifest handles
     * orientation changes itself, so turning does not restart the activity.
     */
    @Command
    fun setPortraitLock(invoke: Invoke) {
        val args = invoke.parseArgs(PortraitLockArgs::class.java)
        activity.runOnUiThread {
            activity.requestedOrientation = if (args.locked && isPhone()) {
                ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
            } else {
                ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            }
        }
        invoke.resolve()
    }

    /**
     * Whether the display is a phone's, by its shorter side. The display's and
     * not the window's: a tablet's half of a split screen is as narrow as a
     * phone, and would be held upright when made whole again.
     */
    private fun isPhone(): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            // The system's configuration, not the activity's, which in a split
            // screen describes its pane.
            return Resources.getSystem().configuration.smallestScreenWidthDp < 600
        }
        val bounds = activity.windowManager.maximumWindowMetrics.bounds
        return minOf(bounds.width(), bounds.height()) / activity.resources.displayMetrics.density < 600
    }

    @Command
    fun openFile(invoke: Invoke) {
        val args = invoke.parseArgs(PathArgs::class.java)
        val file = File(args.path)
        if (!file.isFile) {
            invoke.reject("${file.name} is no longer on this device", FILE_MISSING)
            return
        }
        try {
            val intent = Intent(Intent.ACTION_VIEW)
                .setDataAndType(shareableUri(file), mimeTypeOf(file) ?: "*/*")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            activity.startActivity(intent)
            invoke.resolve()
        } catch (ex: ActivityNotFoundException) {
            invoke.reject("No app on this device can open ${file.name}")
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "the file could not be opened")
        }
    }

    /** Hand a finished file to another app through the system's share sheet. */
    @Command
    fun shareFile(invoke: Invoke) {
        val args = invoke.parseArgs(PathArgs::class.java)
        val file = File(args.path)
        if (!file.isFile) {
            invoke.reject("${file.name} is no longer on this device", FILE_MISSING)
            return
        }
        try {
            val uri = shareableUri(file)
            val send = Intent(Intent.ACTION_SEND)
                .setType(mimeTypeOf(file) ?: "*/*")
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            // The read grant travels on the ClipData, which the chooser carries
            // over to whatever is picked; Android 10 and later also draws the
            // sheet's preview of the file from it.
            send.clipData = ClipData.newUri(activity.contentResolver, file.name, uri)
            // A null title is the system's own, in the phone's language. This
            // app is not excluded from the list: all it takes from the sheet
            // is text, a link to download, so a file of any type the phone
            // knows never lists it. Only the `*/*` above, for an extension it
            // has no type for, can; picked there, it finds no link in what it
            // was handed and does nothing.
            activity.startActivity(Intent.createChooser(send, null))
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "the file could not be shared")
        }
    }

    /** A content:// address another app may read, through the manifest's FileProvider. */
    private fun shareableUri(file: File): Uri =
        FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)

    private fun mimeTypeOf(file: File): String? =
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase())

    /**
     * A file written by path into shared storage is not in the media index
     * until something asks for it to be, and the gallery, music players and the
     * system file picker all read that index rather than the disk.
     */
    @Command
    fun scanFile(invoke: Invoke) {
        val args = invoke.parseArgs(PathArgs::class.java)
        val type = MimeTypeMap.getSingleton()
            .getMimeTypeFromExtension(File(args.path).extension.lowercase())
        MediaScannerConnection.scanFile(activity.applicationContext, arrayOf(args.path), arrayOf(type), null)
        invoke.resolve()
    }

    /**
     * What Android knows about this app's connection, asked when a host name
     * could not be looked up: an app is told "No address associated with
     * hostname" whether the phone is offline, the app is not allowed online,
     * or a DNS server is not answering.
     */
    @Command
    fun networkStatus(invoke: Invoke) {
        val manager = activity.getSystemService(ConnectivityManager::class.java)
        // Still the only call that reports an app blocked from the network
        // without waiting for a callback.
        @Suppress("DEPRECATION")
        val blocked = manager.activeNetworkInfo?.detailedState == android.net.NetworkInfo.DetailedState.BLOCKED
        // Null while this app is blocked, as well as when there is no network.
        val network = manager.activeNetwork
        val capabilities = network?.let { manager.getNetworkCapabilities(it) }
        @Suppress("DEPRECATION")
        val vpn = manager.allNetworks.any {
            manager.getNetworkCapabilities(it)?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true
        }

        val result = JSObject()
        result.put("connected", network != null || blocked)
        result.put("blocked", blocked)
        result.put("vpn", vpn)
        result.put("validated", capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) == true)
        result.put("dataSaver", manager.restrictBackgroundStatus == ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED)
        // Wi-Fi as a rule, and a mobile plan the carrier does not count.
        result.put("unmetered", capabilities?.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) == true)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val link = network?.let { manager.getLinkProperties(it) }
            val privateDns = link?.privateDnsServerName ?: if (link?.isPrivateDnsActive == true) "automatic" else null
            privateDns?.let { result.put("privateDns", it) }
        }
        invoke.resolve(result)
    }

    /** This app's page in the system settings, where its data use is allowed. */
    @Command
    fun openAppSettings(invoke: Invoke) {
        try {
            activity.startActivity(
                Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${activity.packageName}"))
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "the app's settings could not be opened")
        }
    }

    @Command
    fun openDownloads(invoke: Invoke) {
        try {
            activity.startActivity(
                Intent(DownloadManager.ACTION_VIEW_DOWNLOADS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "the Downloads folder could not be opened")
        }
    }

    /** Which package this copy is, and which of the app's other two is installed. */
    @Command
    fun packageStatus(invoke: Invoke) {
        val installed = JSArray()
        MOVE_PACKAGES.filter { it != activity.packageName && isInstalled(it) }.forEach { installed.put(it) }
        val result = JSObject()
        result.put("package", activity.packageName)
        result.put("installed", installed)
        invoke.resolve(result)
    }

    @Command
    fun openPackage(invoke: Invoke) {
        val args = invoke.parseArgs(PackageArgs::class.java)
        val launch = args.name.takeIf { it in MOVE_PACKAGES }
            ?.let { activity.packageManager.getLaunchIntentForPackage(it) }
        if (launch == null) {
            invoke.reject("that app is not installed")
            return
        }
        activity.startActivity(launch)
        invoke.resolve()
    }

    /** Android asks the user itself; nothing is removed without their yes. */
    @Command
    fun uninstallPackage(invoke: Invoke) {
        val args = invoke.parseArgs(PackageArgs::class.java)
        if (args.name !in MOVE_PACKAGES) {
            invoke.reject("not one of this app's packages")
            return
        }
        try {
            activity.startActivity(Intent(Intent.ACTION_DELETE, Uri.parse("package:${args.name}")))
            invoke.resolve()
        } catch (ex: ActivityNotFoundException) {
            invoke.reject(ex.message ?: "the app could not be removed")
        }
    }

    private fun isInstalled(name: String): Boolean = try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            activity.packageManager.getPackageInfo(name, PackageManager.PackageInfoFlags.of(0))
        } else {
            @Suppress("DEPRECATION")
            activity.packageManager.getPackageInfo(name, 0)
        }
        true
    } catch (ex: PackageManager.NameNotFoundException) {
        false
    }

    /**
     * Open the system installer on a downloaded update. Android asks the user
     * to allow installs from this app the first time; that screen is shown
     * here, and the install carries on if they allow it.
     */
    @Command
    fun installApk(invoke: Invoke) {
        val args = invoke.parseArgs(PathArgs::class.java)
        if (!canInstallPackages()) {
            val intent = Intent(
                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:${activity.packageName}"),
            )
            try {
                startActivityForResult(invoke, intent, "installPermissionReturned")
            } catch (ex: ActivityNotFoundException) {
                invoke.reject("installing apps is not allowed on this device", INSTALL_PERMISSION_DENIED)
            }
            return
        }
        launchInstaller(invoke, args.path)
    }

    // The result code says nothing here: the settings screen has no answer
    // to give, so the permission itself is checked again.
    @Suppress("UNUSED_PARAMETER")
    @ActivityCallback
    fun installPermissionReturned(invoke: Invoke, result: ActivityResult) {
        if (!canInstallPackages()) {
            invoke.reject("installing apps from this source was not allowed", INSTALL_PERMISSION_DENIED)
            return
        }
        launchInstaller(invoke, invoke.parseArgs(PathArgs::class.java).path)
    }

    /** Before Android 8 the permission is part of the install screen itself. */
    private fun canInstallPackages(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.O || activity.packageManager.canRequestPackageInstalls()

    private fun launchInstaller(invoke: Invoke, path: String) {
        val file = File(path)
        if (!file.isFile) {
            invoke.reject("the downloaded update is missing")
            return
        }
        try {
            val intent = Intent(Intent.ACTION_VIEW)
                .setDataAndType(shareableUri(file), "application/vnd.android.package-archive")
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            activity.startActivity(intent)
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject(ex.message ?: "the installer could not be opened")
        }
    }

    @Command
    fun pickMediaFiles(invoke: Invoke) {
        val args = invoke.parseArgs(PickArgs::class.java)
        val types = if (args.images) arrayOf("video/*", "audio/*", "image/*") else arrayOf("video/*", "audio/*")
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("*/*")
            .putExtra(Intent.EXTRA_MIME_TYPES, types)
            .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
        startActivityForResult(invoke, intent, "mediaFilesPicked")
    }

    @ActivityCallback
    fun mediaFilesPicked(invoke: Invoke, result: ActivityResult) {
        val data = result.data
        if (result.resultCode != Activity.RESULT_OK || data == null) {
            invoke.resolve(pathsResult(emptyList()))
            return
        }

        val uris = mutableListOf<Uri>()
        val clips = data.clipData
        if (clips != null) {
            for (index in 0 until clips.itemCount) uris.add(clips.getItemAt(index).uri)
        } else {
            data.data?.let { uris.add(it) }
        }

        // A video can be gigabytes; copying it must not hold the UI thread.
        Thread {
            try {
                val dir = importsDir()
                invoke.resolve(pathsResult(uris.mapNotNull { copyIntoCache(it, dir) }))
            } catch (ex: Exception) {
                invoke.reject(ex.message ?: "the chosen files could not be read")
            }
        }.start()
    }

    private fun pathsResult(paths: List<String>): JSObject {
        val result = JSObject()
        result.put("paths", JSArray.from(paths.toTypedArray()))
        return result
    }

    /**
     * FFmpeg needs a real path, and a picked document is only a content URI.
     * Copies older than a day are from conversions long finished.
     */
    private fun importsDir(): File {
        val dir = File(activity.cacheDir, "imports")
        dir.mkdirs()
        val cutoff = System.currentTimeMillis() - 24L * 60 * 60 * 1000
        dir.listFiles()?.filter { it.lastModified() < cutoff }?.forEach { it.delete() }
        return dir
    }

    private fun copyIntoCache(uri: Uri, dir: File): String? {
        val resolver = activity.contentResolver
        var name = "media"
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst() && !cursor.isNull(0)) name = cursor.getString(0)
        }
        name = name.replace('/', '_').replace('\u0000', '_').ifBlank { "media" }

        var target = File(dir, name)
        var attempt = 2
        while (target.exists()) {
            val stem = name.substringBeforeLast('.', name)
            val ext = name.substringAfterLast('.', "")
            target = File(dir, if (ext.isEmpty()) "$stem ($attempt)" else "$stem ($attempt).$ext")
            attempt++
        }

        val input = resolver.openInputStream(uri) ?: return null
        input.use { source -> target.outputStream().use { source.copyTo(it) } }
        return target.absolutePath
    }

    companion object {
        private const val REQUEST_STORAGE = 7301
        private const val REQUEST_NOTIFICATIONS = 7302

        /** Matched by `android.rs`, which reports it as a permission error. */
        private const val INSTALL_PERMISSION_DENIED = "INSTALL_PERMISSION_DENIED"

        /** Matched by `android.rs`, which reports it as a file that is gone. */
        private const val FILE_MISSING = "FILE_MISSING"

        /**
         * The package the app was first published under, and the one it moved
         * to; the same code runs under either (see `packageMove.ts`).
         */
        private val MOVE_PACKAGES = listOf("io.universaldownloader.app", "app.umdplus")

        // The icons of src/theme/colours.json, whose aliases
        // scripts/generate/launcher-icons.mjs writes into the manifest.
        private val LAUNCHER_ICONS = listOf("default", "blue", "emerald", "violet", "rose", "cyan", "graphite")

        private fun launcherAlias(icon: String, black: Boolean): String =
            "io.universaldownloader.app.Launcher" + icon.replaceFirstChar { it.uppercase() } + if (black) "Black" else ""
    }
}
