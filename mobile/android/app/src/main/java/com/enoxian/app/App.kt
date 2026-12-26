package com.enoxian.app

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.flow.MutableStateFlow

sealed interface Screen {
    data object Home : Screen
    data object Pair : Screen
    data class Join(val invite: String = "") : Screen
    data object Settings : Screen
    data class Chat(val circle: String) : Screen
    data class Members(val circle: String) : Screen
}

/** Screens survive the process being ended in the background. */
private val stackSaver = listSaver<List<Screen>, String>(
    save = { stack ->
        stack.map {
            when (it) {
                Screen.Home -> "home"
                Screen.Pair -> "pair"
                Screen.Settings -> "settings"
                is Screen.Join -> "join ${it.invite}"
                is Screen.Chat -> "chat ${it.circle}"
                is Screen.Members -> "members ${it.circle}"
            }
        }
    },
    restore = { saved ->
        saved.map {
            val rest = it.substringAfter(' ', "")
            when (it.substringBefore(' ')) {
                "pair" -> Screen.Pair
                "settings" -> Screen.Settings
                "join" -> Screen.Join(rest)
                "chat" -> Screen.Chat(rest)
                "members" -> Screen.Members(rest)
                else -> Screen.Home
            }
        }
    },
)

@Composable
fun App(model: AppModel, invite: MutableStateFlow<String?>) {
    var stack by rememberSaveable(stateSaver = stackSaver) { mutableStateOf(listOf(Screen.Home)) }
    val back = { if (stack.size > 1) stack = stack.dropLast(1) }
    val go = { screen: Screen -> stack = stack + screen }
    val home = { stack = listOf(Screen.Home) }

    val tapped by invite.collectAsStateWithLifecycle()
    LaunchedEffect(tapped) {
        tapped?.let {
            stack = listOf(Screen.Home, Screen.Join(it))
            invite.value = null
        }
    }

    val notices = remember { SnackbarHostState() }
    val failed by rememberUpdatedState(stringResource(R.string.something_failed))
    LaunchedEffect(model) {
        model.failures.collect {
            notices.showSnackbar(failed.format(it))
        }
    }

    BackHandler(enabled = stack.size > 1) { back() }
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        when (val screen = stack.last()) {
            Screen.Home -> HomeScreen(model, go)
            Screen.Pair -> PairScreen(model, back, home)
            is Screen.Join -> JoinScreen(model, screen.invite, back, home)
            Screen.Settings -> SettingsScreen(model, back, go)
            is Screen.Chat -> ChatScreen(model, screen.circle, back, go)
            is Screen.Members -> MembersScreen(model, screen.circle, back, home)
        }
        Box(contentAlignment = Alignment.BottomCenter) {
            SnackbarHost(notices, Modifier.navigationBarsPadding().imePadding())
        }
    }
}
