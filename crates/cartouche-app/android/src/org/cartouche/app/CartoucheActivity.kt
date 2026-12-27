package org.cartouche.app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import dev.rune.RuneActivity
import java.io.File

/** Rune's activity, which also gives the updates (`src/platform/android.rs`) and the games what only Android has. */
class CartoucheActivity : RuneActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        // Before Rune starts the app, which asks whether it updates itself.
        System.loadLibrary(nativeLibraryName())
        Updates.start(applicationContext)
        super.onCreate(savedInstanceState)
        Play.created(this)
        Gamepads.created(applicationContext)
    }

    override fun dispatchKeyEvent(event: KeyEvent) = Gamepads.key(event) || super.dispatchKeyEvent(event)

    override fun dispatchGenericMotionEvent(event: MotionEvent) =
        Gamepads.motion(event) || super.dispatchGenericMotionEvent(event)

    override fun onDestroy() {
        Play.destroyed(this)
        super.onDestroy()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) Play.focused(this)
    }

    override fun onResume() {
        super.onResume()
        Updates.resumed(this)
    }

    override fun onPause() {
        Updates.paused()
        super.onPause()
    }
}

/** Hands a downloaded APK to Android's own installer, and shows its confirmation screen. */
object Updates {
    private const val STATUS = "org.cartouche.app.INSTALL_STATUS"

    private lateinit var context: Context
    private var front: CartoucheActivity? = null

    /** Android's confirmation screen, kept while the app is not in front: it could not open. */
    private var confirmation: Intent? = null
    private var asked = false

    fun start(context: Context) {
        if (this::context.isInitialized) return
        this.context = context
        val filter = IntentFilter(STATUS)
        if (Build.VERSION.SDK_INT >= 33) {
            context.registerReceiver(status, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("UnspecifiedRegisterReceiverFlag")
            context.registerReceiver(status, filter)
        }
        val version = context.packageManager.getPackageInfo(context.packageName, 0).versionName
        nativeStart(version ?: "", context.filesDir.path, context.cacheDir.path)
    }

    fun resumed(activity: CartoucheActivity) {
        front = activity
        when {
            confirmation != null -> ask()
            // Back from the confirmation screen without an answer: the player left it. If they did
            // accept, Android stops the app in a moment and this is not seen.
            asked -> over(failed = false)
        }
    }

    fun paused() {
        front = null
    }

    private fun ask() {
        val activity = front ?: return
        val page = confirmation ?: return
        confirmation = null
        asked = true
        activity.startActivity(page)
    }

    private fun over(failed: Boolean) {
        confirmation = null
        asked = false
        nativeNotInstalled(failed)
    }

    /** Called by the library, from a thread of its own. */
    @JvmStatic
    fun install(path: String) {
        val apk = File(path)
        val installer = context.packageManager.packageInstaller
        // What an earlier try left.
        installer.mySessions.forEach { installer.abandonSession(it.sessionId) }
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(apk.length())
        val id = installer.createSession(params)
        installer.openSession(id).use { session ->
            session.openWrite("cartouche.apk", 0, apk.length()).use { out ->
                apk.inputStream().use { it.copyTo(out) }
                session.fsync(out)
            }
            val intent = Intent(STATUS).setPackage(context.packageName)
            // Mutable: the installer writes its answer into it.
            val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or mutable
            current = id
            session.commit(PendingIntent.getBroadcast(context, id, intent, flags).intentSender)
        }
    }

    @Volatile private var current = -1

    private val status = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            // An earlier try, abandoned.
            if (intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1) != current) return
            when (intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
                PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                    @Suppress("DEPRECATION")
                    confirmation = intent.getParcelableExtra(Intent.EXTRA_INTENT)
                    if (confirmation == null) over(failed = true) else ask()
                }
                PackageInstaller.STATUS_SUCCESS -> {}
                PackageInstaller.STATUS_FAILURE_ABORTED -> over(failed = false)
                else -> over(failed = true)
            }
        }
    }

    private external fun nativeStart(version: String, files: String, cache: String)

    private external fun nativeNotInstalled(failed: Boolean)
}
