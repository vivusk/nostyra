package com.nostyra.launcher

import android.app.Activity
import android.content.Context
import android.content.res.Configuration
import android.hardware.input.InputManager
import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTrack
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.ViewGroup
import android.view.ViewConfiguration
import android.window.OnBackInvokedDispatcher
import android.view.WindowManager.LayoutParams
import android.widget.Toast
import androidx.core.view.WindowCompat
import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** What a thread gets otherwise is little for our cores of the later consoles. */
private const val STACK_BYTES = 8L * 1024 * 1024
/** Preferences with the player's changes to the pads. */
internal const val PAD_EDITS = "pad-edits"

/** A Surface and audio track owned independently of the launcher WebView. */
class GameActivity : Activity(), SurfaceHolder.Callback {
    companion object {
        // The worker and its native core outlive Activity recreation in this process.
        @Volatile private var owner: GameActivity? = null
        @Volatile private var currentActivity: GameActivity? = null

        fun restoreDetachedSession(activity: Activity) {
            val session = owner ?: return
            if (!activity.hasWindowFocus() || currentActivity?.hasWindowFocus() == true) return
            val intent = android.content.Intent(activity, GameActivity::class.java)
            session.intent.extras?.let { intent.putExtras(it) }
            activity.startActivity(intent)
        }
    }
    private val sessionOwner: GameActivity get() = owner ?: this
    private lateinit var surface: SurfaceView
    private lateinit var screen: GameScreenLayout
    /** Read by the worker, also while a new Activity is not set up yet. */
    private val screens get() = if (::screen.isInitialized) screen.screens else emptyList()
    private val buttons = GameControls()
    internal val inputMask: Int get() = buttons.buttons()
    @Volatile internal var renderedFrames = 0
    private val inputListener = object : InputManager.InputDeviceListener {
        override fun onInputDeviceAdded(deviceId: Int) { sessionOwner.motors.devicesChanged() }
        override fun onInputDeviceChanged(deviceId: Int) { sessionOwner.motors.devicesChanged() }
        override fun onInputDeviceRemoved(deviceId: Int) {
            sessionOwner.buttons.set("device:$deviceId", 0)
            sessionOwner.motors.devicesChanged()
        }
    }
    private enum class Action { FLUSH, EXIT, LOAD_STATE, SAVE_STATE }
    private data class Command(val action: Action, val slot: Int = 0, val done: CountDownLatch? = null)
    private val commands = LinkedBlockingQueue<Command>()
    @Volatile private var visible = false
    @Volatile private var surfaceReady = false
    @Volatile private var saveBlocked = false
    internal val waitingForSaveRetry: Boolean get() = sessionOwner.saveBlocked
    /** The system and the game, for what the player chose in it. */
    private val gameKey by lazy {
        val path = java.io.File(intent.getStringExtra("states").orEmpty())
        "${path.parentFile?.name}/${path.name}"
    }
    private val states by lazy {
        GameStates(getSharedPreferences("save-state-slots", Context.MODE_PRIVATE), gameKey)
    }
    private val speed = GameSpeed()
    private val analog = GameAnalog()
    private val dualScreen = GameDualScreen()
    private val wiiRemote = GameWiiRemote()
    private val wiiGrip by lazy {
        GameWiiGrip(getSharedPreferences("wii-grips", Context.MODE_PRIVATE), gameKey)
    }
    private val views by lazy {
        GameScreenViews(getSharedPreferences("screen-views", Context.MODE_PRIVATE), gameKey)
    }
    private val rewind = GameRewind(::refreshRewindUi)
    private val motors by lazy { DeviceMotors(applicationContext) }
    private val rumble by lazy { GameRumble(motors) }
    private var editor: PadEditor? = null
    /** The game waits while its controls are edited. */
    @Volatile private var editing = false
    /** The surface is empty after another size, also while the game waits. */
    @Volatile private var redraw = false
    private var fastForwardDownTime = 0L
    private var worker: Thread? = null
    private val menu = GameMenu()
    /** Another one when a Wii Remote is held in another way; the worker reads only what stays the same. */
    private lateinit var profile: PadProfile

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Apps targeting API 36+ no longer get onBackPressed on Android 16+: without this callback
        // Back would close the game without saving the resume point.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT) { requestExit() }
        }
        val firstActivity = owner == null
        if (firstActivity) owner = this
        currentActivity = this
        WindowCompat.setDecorFitsSystemWindows(window, false)
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = if (Build.VERSION.SDK_INT >= 30) {
                LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            } else {
                LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        buildScreen()
        (getSystemService(Context.INPUT_SERVICE) as InputManager).registerInputDeviceListener(inputListener, null)
        val values = listOf("core", "rom", "system", "save", "journal", "states").map { intent.getStringExtra(it) }
        if (values.any { it.isNullOrBlank() }) { finish(); return }
        @Suppress("UNCHECKED_CAST") val args = values as List<String>
        if (firstActivity) {
            intent.getStringExtra("patchNotice")?.let { showError(it) }
            worker = Thread(null, { runGame(args) }, "nostyra-emulation", STACK_BYTES).also { it.start() }
        }
    }

    /** The picture and the pad for the way the game is played now. */
    private fun buildScreen() {
        profile = padProfile(intent.getStringExtra("core"), intent.getStringExtra("systemLabel"), wiiGrip.chosen)
        sessionOwner.wiiRemote.grip = profile.grip
        surface = SurfaceView(this).also { it.holder.addCallback(this) }
        screen = GameScreenLayout(
            context = this,
            surface = surface,
            profile = profile,
            setTouch = { source, mask -> sessionOwner.buttons.set("touch:$source", mask) },
            loadState = { queueState(Action.LOAD_STATE) },
            saveState = { queueState(Action.SAVE_STATE) },
            menu = ::openMenu,
            fastForward = ::handleFastForward,
            setStick = { right, x, y -> sessionOwner.buttons.setTouchStick(right, x, y) },
            toggleAnalog = ::toggleAnalog,
            onRewind = ::holdRewind,
            chosenView = { portrait -> views[portrait] },
            onRearranged = {
                sessionOwner.buttons.clearTouch()
                cancelHold()
            },
            nextView = ::showNextView,
            pen = { sessionOwner.buttons.pen },
            editsStore = PadEditsStore(getSharedPreferences(PAD_EDITS, Context.MODE_PRIVATE)),
        )
        showSpeed()
        showRewind()
        screen.showAnalog(sessionOwner.analog.enabled)
        setContentView(screen)
        updateOrientation(resources.configuration)
    }

    /** The menu closes: another way to hold a Wii Remote needs another pad. Rebuilt in place, so
     *  an exit chosen at the same moment never meets an Activity that is being created again. */
    private fun showChosenGrip() {
        val shown = profile.grip ?: return
        if (isFinishing || isDestroyed || wiiGrip.chosen == shown) return
        screen.cancelTouches()
        sessionOwner.buttons.clearTouch()
        cancelHold()
        buildScreen()
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        updateOrientation(newConfig)
    }

    private fun updateOrientation(config: Configuration) {
        val wide = config.orientation == Configuration.ORIENTATION_LANDSCAPE
        screen.showFullscreen(window, wide)
        sessionOwner.menu.relayout(this)
        sessionOwner.states.relayoutPicker(this)
    }

    private fun showNextView() {
        val portrait = screen.portrait
        views.choose(portrait, views[portrait].next(portrait))
        screen.rearrange()
    }

    private fun handleFastForward(event: MotionEvent) {
        val speed = sessionOwner.speed
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                // Split touch events can retain another finger's gesture start time.
                fastForwardDownTime = event.eventTime
                speed.press()
            }
            MotionEvent.ACTION_UP -> speed.release(
                event.eventTime - fastForwardDownTime,
                ViewConfiguration.getLongPressTimeout().toLong(),
            )
            MotionEvent.ACTION_CANCEL -> speed.cancelHold()
            else -> return
        }
        showSpeed()
    }

    private fun cancelHold() {
        sessionOwner.speed.cancelHold()
        holdRewind(false)
        showSpeed()
    }

    private fun holdRewind(held: Boolean) {
        sessionOwner.rewind.hold(held)
        showRewind()
    }

    private fun refreshRewindUi() {
        currentActivity?.runOnUiThread { currentActivity?.showRewind() }
    }

    private fun showRewind() {
        val state = sessionOwner.rewind
        screen.showRewind(state.available, state.active)
    }

    private fun showSpeed() {
        screen.showFastForward(sessionOwner.speed.fastForward)
    }

    private fun toggleAnalog() {
        val session = sessionOwner
        screen.cancelTouches()
        session.buttons.clearTouch()
        cancelHold()
        val enabled = !session.analog.enabled
        session.analog.enabled = enabled
        screen.showAnalog(enabled)
    }

    private fun openMenu() {
        val session = sessionOwner
        screen.cancelTouches()
        session.buttons.clearTouch()
        cancelHold()
        val states = session.states
        session.menu.show(this, GameMenuState(
            label = profile.label,
            slot = states.selected,
            slotSaved = states.selectedSaved,
            speed = session.speed.base,
            analog = if (profile.kind == PadKind.PS1) session.analog.enabled else null,
            lidClosed = if (profile.kind == PadKind.DS) session.dualScreen.closed else null,
            grip = profile.grip,
        ), GameMenuActions(
            save = { queueState(Action.SAVE_STATE) },
            load = { queueState(Action.LOAD_STATE) },
            // The picker returns to the menu when it closes.
            pickSlot = { states.pick(this, profile.label, profile.kind == PadKind.DS) { openMenu() } },
            selectSpeed = { speed ->
                session.speed.select(speed)
                showSpeed()
            },
            toggleAnalog = ::toggleAnalog,
            toggleLid = { session.dualScreen.closed = !session.dualScreen.closed },
            chooseGrip = { wiiGrip.chosen = it },
            editControls = ::openEditor,
            exit = { session.commands.offer(Command(Action.EXIT)) },
        ), onClosing = ::showChosenGrip)
    }

    private fun openEditor() {
        // The menu may have chosen another pad.
        showChosenGrip()
        val session = sessionOwner
        session.editing = true
        screen.editing = true
        val aspect = { profile.displayAspect ?: session.states.frameAspect ?: GAME_ASPECT }
        editor = PadEditor(this, screen, aspect, ::closeEditor).also {
            addContentView(it, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
        }
    }

    private fun closeEditor() {
        val open = editor ?: return
        editor = null
        (open.parent as? ViewGroup)?.removeView(open)
        screen.editing = false
        openMenu()
        sessionOwner.editing = false
    }

    private fun queueState(action: Action) {
        val session = sessionOwner
        session.commands.offer(Command(action, session.states.selected))
    }

    private fun runGame(args: List<String>) {
        var audio: AudioTrack? = null
        var opened = false
        var startedAt = 0L
        var playNanos = 0L
        val presenter = GameFramePresenter()
        val frameClock = GameFrameClock()
        val displayAspect = profile.displayAspect
        try {
            GameSession.nativeOpen(args[0], args[1], args[2], args[3], args[4], args[5])
            opened = true
            rewind.open(intent.getBooleanExtra("rewind", false))
            if (intent.getBooleanExtra("resume", false)) {
                try { GameSession.nativeState(GameStates.RESUME_SLOT, true) }
                catch (error: Exception) { showError("Could not resume: ${error.message}") }
            }
            states.refresh()
            GameSession.nativeStateNotice()?.let { showError(it) }
            if (GameSession.nativeRecovered()) showError("An interrupted save was restored.")
            val sampleRate = GameSession.nativeRate().toInt().coerceIn(8000, 192000)
            val size = AudioTrack.getMinBufferSize(sampleRate, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT).coerceAtLeast(sampleRate / 5 * 4)
            audio = AudioTrack.Builder().setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_GAME).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build()).setAudioFormat(AudioFormat.Builder().setSampleRate(sampleRate).setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build()).setTransferMode(AudioTrack.MODE_STREAM).setBufferSizeInBytes(size).build()
            val soundNanos = TimeUnit.SECONDS.toNanos(audio.bufferSizeInFrames.toLong()) / sampleRate
            var playing = false
            var lastFlush = System.nanoTime()
            var lastPicture = lastFlush - 16_000_000L
            while (true) {
                val command = commands.poll()
                if (command != null) {
                    if (playing && command.action != Action.SAVE_STATE) {
                        audio.pause()
                        audio.flush()
                        playing = false
                    }
                    when (command.action) {
                        Action.LOAD_STATE, Action.SAVE_STATE -> {
                            if (command.action == Action.LOAD_STATE) presenter.discard()
                            showError(states.perform(command.slot, load = command.action == Action.LOAD_STATE))
                        }
                        Action.FLUSH -> flushCartridge(command)
                        Action.EXIT -> if (flushCartridge(command)) {
                            if (renderedFrames > 0 && intent.getBooleanExtra("autoSave", true)) {
                                try { states.save(GameStates.RESUME_SLOT) }
                                catch (error: Exception) { showError("Could not save resume point: ${error.message}") }
                            }
                            break
                        }
                    }
                }
                if (!visible || !surfaceReady || saveBlocked || menu.open || states.picking || editing) {
                    rumble.stop()
                    frameClock.reset()
                    presenter.discard()
                    GameSession.nativeAchievementIdle()
                    GameSession.nativeAchievementNotice()?.let { showError(it) }
                    if (playing) { audio.pause(); audio.flush(); playing = false }
                    Thread.sleep(30)
                    if (redraw && visible && surfaceReady) {
                        redraw = false
                        states.withLastFrame { pixels, width, height ->
                            presenter.submit(
                                surface.holder, pixels, width, height, fillHeight = false,
                                displayAspect = displayAspect, screens = currentActivity?.screens.orEmpty(),
                            )
                        }
                        // Taken before the next round discards it.
                        Thread.sleep(30)
                    }
                    continue
                }
                val rewinding = rewind.active
                val rate = if (rewinding) PlaybackSpeed.NORMAL else speed.current
                val normalAudio = !rewinding && rate == PlaybackSpeed.NORMAL
                if (normalAudio && !playing) {
                    audio.play()
                    playing = true
                } else if (!normalAudio && playing) {
                    audio.pause()
                    audio.flush()
                    playing = false
                }
                val started = System.nanoTime()
                val pixels = if (rewinding) {
                    rumble.stop()
                    GameSession.nativeAchievementIdle()
                    rewind.step()
                } else {
                    // Render fewer preview frames at the highest speeds to leave time for emulation.
                    val video = normalAudio || started - lastPicture >= rate.previewIntervalNanos
                    when (profile.kind) {
                        PadKind.PS1 -> analog.beforeFrame(buttons)
                        PadKind.N64, PadKind.DREAMCAST, PadKind.PSP, PadKind.GAMECUBE, PadKind.PS2,
                        PadKind.WII, PadKind.WII_REMOTE, PadKind.WII_SIDEWAYS -> sendSticks(buttons)
                        PadKind.DS -> dualScreen.beforeFrame(buttons)
                        PadKind.SNES, PadKind.TWO_BUTTONS, PadKind.GBA, PadKind.MEGA_DRIVE, PadKind.MASTER_SYSTEM,
                        PadKind.GAME_GEAR, PadKind.ATARI_2600, PadKind.ATARI_7800, PadKind.LYNX -> {}
                    }
                    wiiRemote.beforeFrame(buttons)
                    val frame = GameSession.nativeFrame(inputMask, video, normalAudio)
                    rumble.afterFrame(GameSession.nativeRumble(), TimeUnit.NANOSECONDS.toMillis(started))
                    rewind.afterFrame(rate)
                    if (startedAt == 0L) {
                        startedAt = TimeUnit.MILLISECONDS.toSeconds(System.currentTimeMillis())
                    }
                    renderedFrames++
                    frame
                }
                GameSession.nativeAchievementNotice()?.let { showError(it) }
                if (pixels != null) {
                    val width = GameSession.nativeWidth()
                    val height = GameSession.nativeHeight()
                    states.rememberFrame(pixels, width, height)
                    presenter.submit(
                        surface.holder, pixels, width, height, fillHeight = false,
                        displayAspect = displayAspect,
                        screens = currentActivity?.screens.orEmpty(),
                    )
                    lastPicture = started
                }
                if (normalAudio) {
                    val samples = GameSession.nativeAudio()
                    val ready = audio.write(samples, 0, samples.size, AudioTrack.WRITE_NON_BLOCKING).coerceAtLeast(0)
                    if (ready < samples.size) {
                        // All the sound that fits is ready, so there is no time to win back.
                        frameClock.reset()
                        audio.write(samples, ready, samples.size - ready, AudioTrack.WRITE_BLOCKING)
                    }
                }
                if (!rewinding && System.nanoTime() - lastFlush >= TimeUnit.SECONDS.toNanos(5)) {
                    try { GameSession.nativeFlush() } catch (error: Exception) { showError("Could not save: ${error.message}") }
                    lastFlush = System.nanoTime()
                }
                val interval = if (rate == PlaybackSpeed.UNLIMITED) 0L else rate.frameIntervalNanos(GameSession.nativeFps())
                val remaining = frameClock.waitNanos(started, System.nanoTime(), interval, if (normalAudio) soundNanos else 0L)
                if (remaining > 0) TimeUnit.NANOSECONDS.sleep(remaining)
                playNanos += System.nanoTime() - started
            }
        } catch (error: Exception) { showError(error.message ?: "Could not start game") }
        finally {
            rumble.stop()
            presenter.close()
            audio?.release()
            // Keep the core and its dirty memory alive until a failed write can be retried.
            if (opened) {
                var saved = false
                while (!saved) {
                    try { GameSession.nativeFlush(); saved = true }
                    catch (error: Exception) {
                        showError("Could not save: ${error.message}. Open Menu → Exit game to retry.")
                        saveBlocked = true
                        commands.take().done?.countDown()
                    }
                }
            }
            GameSession.nativeClose(startedAt, TimeUnit.NANOSECONDS.toSeconds(playNanos))
            val activity = currentActivity
            owner = null
            activity?.runOnUiThread { activity.finish() }
        }
    }

    private fun flushCartridge(command: Command): Boolean {
        try {
            GameSession.nativeFlush()
            saveBlocked = false
            return true
        } catch (error: Exception) {
            saveBlocked = true
            showError("Could not save: ${error.message}. Open Menu → Exit game to retry.")
            return false
        } finally {
            command.done?.countDown()
        }
    }

    private fun showError(message: String) {
        val activity = currentActivity ?: return
        activity.runOnUiThread { Toast.makeText(activity, message, Toast.LENGTH_LONG).show() }
    }
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus && currentActivity === this) {
            // Dialogs receive key-up events while the game window is unfocused.
            screen.cancelTouches()
            sessionOwner.buttons.clear()
            cancelHold()
        }
    }

    override fun onResume() { super.onResume(); sessionOwner.visible = true }
    override fun onPause() {
        val session = owner
        if (session == null) { super.onPause(); return }
        session.visible = false
        screen.cancelTouches()
        session.buttons.clear()
        cancelHold()
        val done = CountDownLatch(1)
        session.commands.offer(Command(Action.FLUSH, done = done))
        done.await(2, TimeUnit.SECONDS)
        super.onPause()
    }
    override fun onDestroy() {
        if (editor != null) sessionOwner.editing = false
        sessionOwner.menu.dismiss(this)
        sessionOwner.states.dismissPicker(this)
        (getSystemService(Context.INPUT_SERVICE) as InputManager).unregisterInputDeviceListener(inputListener)
        if (currentActivity === this) currentActivity = null
        super.onDestroy()
    }
    @Deprecated("Android 12L and older; newer versions use the OnBackInvokedCallback from onCreate")
    override fun onBackPressed() { requestExit() }
    private fun requestExit() {
        if (editor != null) closeEditor() else sessionOwner.commands.offer(Command(Action.EXIT))
    }
    override fun surfaceCreated(holder: SurfaceHolder) {
        val session = sessionOwner
        session.surface = surface
        session.surfaceReady = true
    }
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        val session = sessionOwner
        session.surface = surface
        session.surfaceReady = true
        session.redraw = true
    }
    override fun surfaceDestroyed(holder: SurfaceHolder) {
        val session = sessionOwner
        if (session.surface.holder === holder) session.surfaceReady = false
    }
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val bit = when (event.keyCode) {
            KeyEvent.KEYCODE_DPAD_UP -> 4
            KeyEvent.KEYCODE_DPAD_DOWN -> 5
            KeyEvent.KEYCODE_DPAD_LEFT -> 6
            KeyEvent.KEYCODE_DPAD_RIGHT -> 7
            KeyEvent.KEYCODE_BUTTON_A -> 0
            KeyEvent.KEYCODE_BUTTON_B -> 8
            KeyEvent.KEYCODE_BUTTON_X -> 1
            KeyEvent.KEYCODE_BUTTON_Y -> 9
            KeyEvent.KEYCODE_BUTTON_SELECT -> 2
            KeyEvent.KEYCODE_BUTTON_START -> 3
            KeyEvent.KEYCODE_BUTTON_L1 -> 10
            KeyEvent.KEYCODE_BUTTON_R1 -> 11
            KeyEvent.KEYCODE_BUTTON_L2 -> 12
            KeyEvent.KEYCODE_BUTTON_R2 -> 13
            else -> return super.dispatchKeyEvent(event)
        }
        if (event.action == KeyEvent.ACTION_DOWN) sessionOwner.buttons.setBit("device:${event.deviceId}", bit, true) else if (event.action == KeyEvent.ACTION_UP) sessionOwner.buttons.setBit("device:${event.deviceId}", bit, false)
        return true
    }
}
