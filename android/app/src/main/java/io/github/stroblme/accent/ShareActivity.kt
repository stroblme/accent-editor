package io.github.stroblme.accent

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import io.github.stroblme.accent.ui.AccentTheme
import io.github.stroblme.accent.ui.ShareSheet

/**
 * The sheet another app's share opens over that app. It is a task of its own, which waits among
 * the recent apps until it is answered, so the launcher still leads to the vault.
 */
class ShareActivity : ComponentActivity() {
    private val model: ShareModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        model.start(intent.share(), intent.type)
        setContent {
            AccentTheme {
                ShareSheet(
                    model,
                    onAccent = {
                        startActivity(
                            Intent(this, MainActivity::class.java)
                                .setAction(Intent.ACTION_MAIN)
                                .addCategory(Intent.CATEGORY_LAUNCHER)
                                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                        )
                        finishAndRemoveTask()
                    },
                    onDone = ::finishAndRemoveTask,
                )
            }
        }
    }
}
