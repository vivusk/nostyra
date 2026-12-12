package org.nostyra.launcher

import android.app.Application

class NostyraApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        RomTreePlugin.clearStaging(cacheDir)
    }
}
