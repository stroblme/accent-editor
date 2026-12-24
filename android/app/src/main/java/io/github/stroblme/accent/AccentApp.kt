package io.github.stroblme.accent

import android.app.Application
import java.io.File
import kotlinx.coroutines.flow.MutableSharedFlow

class AccentApp : Application() {
    /** Where shared files wait to be added; what a killed process left there goes first. */
    val shares: File by lazy { File(cacheDir, "share").apply { deleteRecursively() } }

    /** What a share wrote and the vault it went to, for the vault to hear of where it is open. */
    val shared = MutableSharedFlow<Pair<String, List<String>>>(extraBufferCapacity = 16)

    override fun onCreate() {
        super.onCreate()
        Native.setUp(this)
    }
}
