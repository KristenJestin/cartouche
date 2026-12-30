package org.cartouche.app

import android.Manifest
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.KeyEvent
import android.view.MotionEvent
import dev.rune.RuneActivity
import java.io.File
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Rune's activity, which also gives the updates (`src/platform/android.rs`) and the games what only Android has. */
class CartoucheActivity : RuneActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        // Before Rune starts the app, which asks whether it updates itself.
        System.loadLibrary(nativeLibraryName())
        Updates.start(applicationContext)
        super.onCreate(savedInstanceState)
        // Android would fade its own picture away over the app's first image, which is the same one:
        // the logo leaves from there.
        if (Build.VERSION.SDK_INT >= 31) splashScreen.setOnExitAnimationListener { it.remove() }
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

    override fun onRequestPermissionsResult(asked: Int, permissions: Array<out String>, results: IntArray) {
        if (asked == Updates.NOTIFICATIONS) Updates.answered()
        super.onRequestPermissionsResult(asked, permissions, results)
    }

    override fun onPause() {
        Updates.paused()
        super.onPause()
    }
}

/** Hands a downloaded APK to Android's own installer, and shows its confirmation screen if it has one. */
object Updates {
    /** Another name at each launch: before Android 13 any app could send it, if it knew it. */
    private val STATUS = "org.cartouche.app.INSTALL_STATUS." + UUID.randomUUID()

    /** The request to show notifications, and the file that remembers it was made. */
    const val NOTIFICATIONS = 60
    private const val MEMORY = "updates"

    /** A session is at 0.8 once Android has the whole file, and at 0.9 once it installs it. */
    private const val ACCEPTED = 0.85f

    /** How many seconds an installation may take before Android is asked to give it up. */
    private const val LOOKS = 60

    private lateinit var context: Context
    private val main = Handler(Looper.getMainLooper())
    private var front: CartoucheActivity? = null

    /** Android's confirmation screen, kept while the app is not in front: it could not open. */
    private var confirmation: Intent? = null
    private var asked = false

    fun start(context: Context) {
        if (this::context.isInitialized) return
        this.context = context
        clear()
        // The player is here: it has nothing more to say.
        context.getSystemService(NotificationManager::class.java)?.cancel(Updated.ID)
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
            asked -> look(current, LOOKS)
        }
    }

    /**
     * Back from the confirmation screen. A refusal is told by Android; the two others are not: the
     * player accepted, and Android stops the app once it has installed; or they left the screen,
     * which then never comes back.
     */
    private fun look(id: Int, looks: Int) {
        main.postDelayed({
            if (asked && id == current) {
                val installer = context.packageManager.packageInstaller
                val progress = installer.getSessionInfo(id)?.progress ?: 0f
                val accepted = progress > ACCEPTED
                // Android 12 says so too of a screen the player left. An installation that really
                // goes on does not hear this, and nothing may start before it ends: only a session
                // that is gone is over. Later versions never say it too early.
                if (!accepted || looks <= 1 && Build.VERSION.SDK_INT < 33) {
                    runCatching { installer.abandonSession(id) }
                }
                if (accepted) look(id, maxOf(looks - 1, 1)) else over(failed = false)
            }
        }, 1000)
    }

    fun paused() {
        front = null
    }

    val isInFront get() = front != null

    /** What an earlier try left, in this launch or in one before. */
    private fun clear() {
        val installer = context.packageManager.packageInstaller
        for (session in installer.mySessions) {
            // One that ends by itself meanwhile is not there any more.
            runCatching { installer.abandonSession(session.sessionId) }
        }
    }

    /**
     * Called by the library at launch, after `clear`, then until it is false: whether Android goes on
     * with what an earlier launch gave it. It does not let go of a session once it installs it. One
     * that was never handed over, or whose screen has no answer yet, is below that progress, and one
     * just abandoned may be listed a moment more.
     */
    @JvmStatic
    fun isInstalling() = context.packageManager.packageInstaller.mySessions.any { it.progress > ACCEPTED }

    /** Released once the player answered about the notifications. */
    @Volatile private var answer: CountDownLatch? = null

    /**
     * Called by the library when the player presses "Install": the first time, asks whether the
     * notification that opens the new version may show. Refused, the rest is the same.
     */
    @JvmStatic
    fun wanted() {
        if (Build.VERSION.SDK_INT < 33) return
        val permission = Manifest.permission.POST_NOTIFICATIONS
        val memory = context.getSharedPreferences(MEMORY, Context.MODE_PRIVATE)
        if (context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED ||
            memory.getBoolean(permission, false)
        ) {
            return
        }
        answer = CountDownLatch(1)
        main.post {
            val activity = front ?: return@post answered()
            memory.edit().putBoolean(permission, true).apply()
            activity.requestPermissions(arrayOf(permission), NOTIFICATIONS)
        }
    }

    fun answered() {
        answer?.countDown()
        answer = null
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
        current = -1
        nativeNotInstalled(failed)
    }

    /** Called by the library, from a thread of its own: gives Android the APK, which installs nothing yet. */
    @JvmStatic
    fun prepare(path: String) {
        val apk = File(path)
        val installer = context.packageManager.packageInstaller
        clear()
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(context.packageName)
        params.setSize(apk.length())
        // Android may still want its window: it then answers STATUS_PENDING_USER_ACTION.
        if (Build.VERSION.SDK_INT >= 31) {
            params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        val id = installer.createSession(params)
        installer.openSession(id).use { session ->
            session.openWrite("cartouche.apk", 0, apk.length()).use { out ->
                apk.inputStream().use { it.copyTo(out) }
                session.fsync(out)
            }
        }
        current = id
        // Installed without a window, the app would stop under the question.
        answer?.await(1, TimeUnit.MINUTES)
    }

    /** The same: Android installs what it was given, and stops the app when it wants. */
    @JvmStatic
    fun install() {
        val id = current
        val intent = Intent(STATUS).setPackage(context.packageName)
        // Mutable: the installer writes its answer into it.
        val mutable = if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or mutable
        val answer = PendingIntent.getBroadcast(context, id, intent, flags)
        context.packageManager.packageInstaller.openSession(id).use { it.commit(answer.intentSender) }
    }

    @Volatile private var current = -1

    private val status = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            // An earlier try, abandoned.
            if (current == -1 || intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, -1) != current) return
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
