package com.nostyra.launcher

import java.util.concurrent.CountDownLatch
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit.MILLISECONDS
import org.junit.Assert.*
import org.junit.Test

class SyncTreeIoTest {
    @Test fun stuckProviderCannotHoldQueueOrReplyTwice() {
        val io = SyncTreeIo("timeout")
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val cancelled = CountDownLatch(1)
        val returned = CountDownLatch(1)
        val replies = LinkedBlockingQueue<String>()
        val queued = LinkedBlockingQueue<String>()
        try {
            io.run(250, cancelled::countDown, {
                started.countDown()
                while (true) {
                    try { release.await(); break } catch (_: InterruptedException) {}
                }
                returned.countDown()
                "late"
            }, { replies.add(it) })
            assertTrue(started.await(200, MILLISECONDS))
            io.run(400, {}, { "unexpected" }, { queued.add(it) })
            assertEquals("timeout", replies.poll(500, MILLISECONDS))
            assertTrue(cancelled.await(200, MILLISECONDS))
            io.run(500, {}, { "ok" }, { replies.add(it) })
            assertEquals("ok", replies.poll(400, MILLISECONDS))
            assertEquals("timeout", queued.poll(550, MILLISECONDS))
            release.countDown()
            assertTrue(returned.await(200, MILLISECONDS))
            assertNull(replies.poll(100, MILLISECONDS))
        } finally {
            release.countDown()
            io.close()
        }
    }
}
