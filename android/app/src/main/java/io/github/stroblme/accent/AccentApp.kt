package io.github.stroblme.accent

import android.app.Application
import java.io.File

class AccentApp : Application() {
    /** Where shared files wait to be added; what a killed process left there goes first. */
    val shares: File by lazy { File(cacheDir, "share").apply { deleteRecursively() } }

    override fun onCreate() {
        super.onCreate()
        Native.setUp(this)
    }
}
