package org.cartouche.app

import android.content.Context
import android.hardware.input.InputManager
import android.os.Handler
import android.os.Looper
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent

/** The gamepads (`src/platform/pads.rs`): which are there, and what their buttons and axes do. */
object Gamepads : InputManager.InputDeviceListener {
    private var input: InputManager? = null

    /** The first of each line that the gamepad has, in the order of `AXES` in `pads_read.rs`. */
    private val AXES = arrayOf(
        intArrayOf(MotionEvent.AXIS_X),
        intArrayOf(MotionEvent.AXIS_Y),
        intArrayOf(MotionEvent.AXIS_Z),
        intArrayOf(MotionEvent.AXIS_RZ),
        intArrayOf(MotionEvent.AXIS_LTRIGGER, MotionEvent.AXIS_BRAKE),
        intArrayOf(MotionEvent.AXIS_RTRIGGER, MotionEvent.AXIS_GAS),
        intArrayOf(MotionEvent.AXIS_HAT_X),
        intArrayOf(MotionEvent.AXIS_HAT_Y),
    )
    private val now = FloatArray(AXES.size)

    fun created(context: Context) {
        if (input != null) return
        val input = context.getSystemService(InputManager::class.java) ?: return
        this.input = input
        input.registerInputDeviceListener(this, Handler(Looper.getMainLooper()))
        input.inputDeviceIds.forEach(::onInputDeviceAdded)
    }

    override fun onInputDeviceAdded(id: Int) {
        val device = input?.getInputDevice(id) ?: return
        if (device.isVirtual || !(says(device, InputDevice.SOURCE_GAMEPAD) || says(device, InputDevice.SOURCE_JOYSTICK))) {
            return
        }
        val face = device.hasKeys(KeyEvent.KEYCODE_BUTTON_A, KeyEvent.KEYCODE_BUTTON_B)
        nativeCame(
            id,
            device.name ?: "",
            device.vendorId,
            device.productId,
            face.all { it },
            has(device, MotionEvent.AXIS_X) || has(device, MotionEvent.AXIS_HAT_X),
            device.keyboardType == InputDevice.KEYBOARD_TYPE_ALPHABETIC,
        )
    }

    override fun onInputDeviceChanged(id: Int) = onInputDeviceAdded(id)

    override fun onInputDeviceRemoved(id: Int) = nativeLeft(id)

    /** Returns whether it was a gamepad's: Android would otherwise make a "back" of some buttons. */
    fun key(event: KeyEvent): Boolean {
        val pressed = when (event.action) {
            KeyEvent.ACTION_DOWN -> true
            KeyEvent.ACTION_UP -> false
            else -> return false
        }
        // Held, Android says it again and again.
        return nativeButton(event.deviceId, event.keyCode, pressed)
    }

    fun motion(event: MotionEvent): Boolean {
        if (!event.isFromSource(InputDevice.SOURCE_JOYSTICK) || event.actionMasked != MotionEvent.ACTION_MOVE) {
            return false
        }
        val device = event.device ?: return false
        var ours = false
        // Android gathers what came since the last image: a short press may be all in the past.
        for (past in 0..event.historySize) {
            AXES.forEachIndexed { at, axes ->
                val axis = axes.firstOrNull { has(device, it) }
                now[at] = when {
                    axis == null -> 0f
                    past < event.historySize -> event.getHistoricalAxisValue(axis, past)
                    else -> event.getAxisValue(axis)
                }
            }
            ours = nativeAxes(event.deviceId, now)
        }
        return ours
    }

    private fun says(device: InputDevice, source: Int) = device.sources and source == source

    private fun has(device: InputDevice, axis: Int) =
        device.getMotionRange(axis, InputDevice.SOURCE_JOYSTICK) != null

    private external fun nativeCame(
        id: Int,
        name: String,
        vendor: Int,
        product: Int,
        faceButtons: Boolean,
        directions: Boolean,
        keyboard: Boolean,
    )

    private external fun nativeLeft(id: Int)

    private external fun nativeButton(id: Int, keyCode: Int, pressed: Boolean): Boolean

    private external fun nativeAxes(id: Int, axes: FloatArray): Boolean
}
