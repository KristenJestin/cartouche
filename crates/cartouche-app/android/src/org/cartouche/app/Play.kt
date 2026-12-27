package org.cartouche.app

import android.content.Context
import android.graphics.Rect
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager.LayoutParams

/** What a game needs of Android (`src/platform/around.rs`): the whole screen, and word of a call or of a headset. */
object Play {
    private val main = Handler(Looper.getMainLooper())
    private var activity: CartoucheActivity? = null
    private var playing = false

    fun created(activity: CartoucheActivity) {
        if (this.activity == null) nativeStart()
        this.activity = activity
        activity.window.decorView.addOnLayoutChangeListener { view, _, _, _, _, _, _, _, _ -> keepEdges(view) }
        if (playing) cover(activity)
        listen(activity.applicationContext)
    }

    fun destroyed(activity: CartoucheActivity) {
        if (this.activity === activity) this.activity = null
    }

    /** Below Android 11 whatever takes the focus also brings the bars back. */
    fun focused(activity: CartoucheActivity) {
        if (playing) cover(activity)
    }

    /** Called by the library, from any thread: a game starts, or ends. */
    @JvmStatic
    fun playing(on: Boolean) {
        main.post {
            playing = on
            activity?.let(::cover)
        }
    }

    private fun cover(activity: CartoucheActivity) {
        val window = activity.window
        // The picture goes beside the camera's hole too; the buttons stay clear of it.
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = when {
                !playing -> LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_DEFAULT
                Build.VERSION.SDK_INT >= 30 -> LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                else -> LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        val view = window.decorView
        if (Build.VERSION.SDK_INT >= 30) {
            val bars = window.insetsController
            if (playing) {
                bars?.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                bars?.hide(WindowInsets.Type.systemBars())
            } else {
                bars?.show(WindowInsets.Type.systemBars())
            }
        } else {
            @Suppress("DEPRECATION")
            val hidden = View.SYSTEM_UI_FLAG_FULLSCREEN or
                View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
            @Suppress("DEPRECATION")
            view.systemUiVisibility =
                if (playing) view.systemUiVisibility or hidden else view.systemUiVisibility and hidden.inv()
        }
        keepEdges(view)
    }

    /** A thumb on the buttons slides over the edges: there it is not Android's "back". */
    private fun keepEdges(view: View) {
        if (Build.VERSION.SDK_INT < 29) return
        view.systemGestureExclusionRects =
            if (playing) listOf(Rect(0, 0, view.width, view.height)) else emptyList()
    }

    private var listening = false

    private fun listen(context: Context) {
        if (listening) return
        listening = true
        val audio = context.getSystemService(AudioManager::class.java) ?: return
        audio.registerAudioDeviceCallback(object : AudioDeviceCallback() {
            /** Android first lists what is already there. */
            private var listed = false

            override fun onAudioDevicesAdded(added: Array<AudioDeviceInfo>) {
                if (listed && added.any { it.isSink }) nativeOutputsChanged()
                listed = true
            }

            override fun onAudioDevicesRemoved(removed: Array<AudioDeviceInfo>) {
                if (removed.any { it.isSink }) nativeOutputsChanged()
            }
        }, main)
        // Before Android 12 a call is noticed when its screen covers the game.
        if (Build.VERSION.SDK_INT >= 31) {
            audio.addOnModeChangedListener(context.mainExecutor) { mode ->
                if (mode != AudioManager.MODE_NORMAL) nativeCalled()
            }
        }
    }

    private external fun nativeStart()

    private external fun nativeOutputsChanged()

    private external fun nativeCalled()
}
