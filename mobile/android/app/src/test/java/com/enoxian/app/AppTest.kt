package com.enoxian.app

import android.app.Application
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.core.app.ApplicationProvider
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeNotNull
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The whole app on the real core, built for this computer. */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w411dp-h891dp-xhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class AppTest {
    @get:Rule
    val screen = createAndroidComposeRule<ComponentActivity>()

    private val invite = MutableStateFlow<String?>(null)

    @Before
    fun open() {
        val context = ApplicationProvider.getApplicationContext<Context>()
        val model = AppModel(core, context.getSharedPreferences("seen", Context.MODE_PRIVATE))
        screen.setContent { EnoxianTheme { App(model, invite) } }
    }

    private fun await(text: String, timeout: Long = 10_000) =
        screen.waitUntil("\"$text\" on screen", timeout) {
            screen.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()
        }

    /** Keep a picture of the screen where ENOXIAN_TEST_SHOTS says, if anywhere. */
    private fun shot(name: String) {
        val folder = System.getenv("ENOXIAN_TEST_SHOTS") ?: return
        screen.waitForIdle()
        val view = screen.activity.window.decorView
        val picture = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
        screen.runOnUiThread { view.draw(Canvas(picture)) }
        File(folder, "$name.png").outputStream().use {
            picture.compress(Bitmap.CompressFormat.PNG, 100, it)
        }
    }

    @Test
    fun a_bad_invite_is_refused_and_can_be_corrected() {
        await("Pair with my computer")
        shot("welcome")
        invite.value = "enoxian://nonsense"
        await("Invite link")
        screen.onNode(hasSetTextAction() and hasText("Your name")).performTextInput("Suzy")
        screen.onNodeWithText("Join").performClick()
        await("That did not work")
        screen.onNodeWithText("enoxian://nonsense").assertExists()
    }

    @Test
    fun pairing_words_are_checked() {
        await("Pair with my computer")
        screen.onNodeWithText("Pair with my computer").performClick()
        screen.onNode(hasSetTextAction() and hasText("Four words")).performTextInput("one two")
        shot("pair")
        screen.onNodeWithText("Continue").performClick()
        await("That did not work")
    }

    /** Needs a desktop: `scripts/test-android.sh` starts one and passes its invite. */
    @Test
    fun it_chats_with_a_desktop() {
        val link = System.getenv("ENOXIAN_TEST_INVITE")
        assumeNotNull(link)
        await("Pair with my computer")
        invite.value = link
        await("Invite link")
        if (screen.onAllNodesWithText("Your name").fetchSemanticsNodes().isNotEmpty()) {
            screen.onNode(hasSetTextAction() and hasText("Your name")).performTextInput("Suzy")
        }
        screen.onNodeWithText("Join").performClick()
        await("hello from the desktop", 60_000)
        shot("circles")
        screen.onNodeWithText("hello from the desktop", substring = true).performClick()
        await("Message #general")
        screen.onNode(hasSetTextAction()).performTextInput("hello from Android")
        screen.onNodeWithContentDescription("Send").performClick()
        screen.waitUntil("the message is posted", 10_000) {
            screen.onAllNodesWithText("hello from Android").fetchSemanticsNodes().size == 1 &&
                screen.onAllNodesWithText("Message #general").fetchSemanticsNodes().isNotEmpty()
        }
        shot("chat")
        screen.onNodeWithContentDescription("Members").performClick()
        await("this phone")
        shot("members")
        // The next save to the desktop goes out on its own.
        Thread.sleep(2_000)
    }

    @Test
    fun the_mention_being_typed_is_the_word_at_the_cursor() {
        assertEquals("suzy/des", mentionAt("ask @suzy/des", 13))
        assertEquals("", mentionAt("@", 1))
        assertEquals(null, mentionAt("mail a@b", 8))
        assertEquals(null, mentionAt("@suzy ", 6))
    }

    private companion object {
        // One per process, as in the app.
        val core by lazy {
            Core.open(File.createTempFile("enoxian", "").apply { delete() }, "Test Phone")
        }
    }
}
