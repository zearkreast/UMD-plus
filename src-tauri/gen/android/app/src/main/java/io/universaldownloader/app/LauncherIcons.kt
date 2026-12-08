package io.universaldownloader.app

import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager

/**
 * The launcher icon: one `activity-alias` of MainActivity per icon of
 * src/theme/colours.json, on the dark tile and on black, written into the
 * manifest by scripts/generate/launcher-icons.mjs. Exactly one is enabled.
 *
 * Android keeps an alias switched on or off across updates, by name. An update
 * that renames or removes the one that was on leaves none on, and the app is
 * installed with no way to it from the home screen -- which an earlier build's
 * AMOLED icon did. [repair] puts the default back whenever that is found.
 */
object LauncherIcons {
    private val ICONS = listOf("default", "blue", "emerald", "violet", "rose", "cyan", "graphite")

    fun known(icon: String): Boolean = icon in ICONS

    private fun alias(icon: String, black: Boolean): String =
        "io.universaldownloader.app.Launcher" + icon.replaceFirstChar { it.uppercase() } + if (black) "Black" else ""

    private fun all(): List<Pair<String, Boolean>> =
        ICONS.flatMap { icon -> listOf(alias(icon, false) to (icon == "default"), alias(icon, true) to false) }

    /** Turn the chosen icon on, and only then the others off: never none. */
    fun select(context: Context, icon: String, black: Boolean) {
        val pm = context.packageManager
        val pkg = context.packageName
        val target = alias(if (known(icon)) icon else "default", black)
        pm.setComponentEnabledSetting(
            ComponentName(pkg, target),
            PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
            PackageManager.DONT_KILL_APP,
        )
        for ((name, _) in all()) {
            if (name == target) continue
            pm.setComponentEnabledSetting(
                ComponentName(pkg, name),
                PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP,
            )
        }
    }

    /** With no icon left on, the default comes back. */
    fun repair(context: Context) {
        val pm = context.packageManager
        val pkg = context.packageName
        val anyOn = all().any { (name, onByDefault) ->
            when (pm.getComponentEnabledSetting(ComponentName(pkg, name))) {
                PackageManager.COMPONENT_ENABLED_STATE_ENABLED -> true
                PackageManager.COMPONENT_ENABLED_STATE_DEFAULT -> onByDefault
                else -> false
            }
        }
        if (!anyOn) select(context, "default", false)
    }
}

/** Runs once an update is installed, before the app is ever opened. */
class LauncherIconRepair : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) {
            LauncherIcons.repair(context)
        }
    }
}
