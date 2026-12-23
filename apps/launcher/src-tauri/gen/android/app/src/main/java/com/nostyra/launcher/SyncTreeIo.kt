package com.nostyra.launcher

import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/** Each generation owns its cache. A provider ignoring cancellation cannot stall later jobs. */
internal class SyncTreeIo<T>(private val timeout: T) {
    private class Generation {
        val worker = Executors.newSingleThreadExecutor()
        val trees = mutableMapOf<String, SyncDocuments>()
    }

    private var current = Generation()
    private val watchdog = Executors.newSingleThreadScheduledExecutor()
    // CancellationSignal.cancel may itself wait on a remote process.
    private val cancellations = Executors.newCachedThreadPool()

    @Synchronized
    fun run(timeoutMs: Long, cancel: () -> Unit, task: (MutableMap<String, SyncDocuments>) -> T, reply: (T) -> Unit) {
        val generation = current
        val done = AtomicBoolean()
        val started = AtomicBoolean()
        val deadline = System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(timeoutMs)
        fun expire() {
            if (!done.compareAndSet(false, true)) return
            synchronized(this) {
                if (started.get() && current === generation) {
                    current = Generation()
                    generation.worker.shutdownNow()
                }
            }
            cancellations.execute(cancel)
            reply(timeout)
        }
        val timer = watchdog.schedule(::expire, timeoutMs, TimeUnit.MILLISECONDS)
        generation.worker.execute {
            started.set(true)
            if (done.get()) return@execute
            if (System.nanoTime() >= deadline) return@execute expire()
            val result = task(generation.trees)
            if (System.nanoTime() >= deadline) return@execute expire()
            if (done.compareAndSet(false, true)) {
                timer.cancel(false)
                reply(result)
            }
        }
    }

    @Synchronized
    fun close() {
        current.worker.shutdownNow()
        watchdog.shutdownNow()
        cancellations.shutdownNow()
    }
}
