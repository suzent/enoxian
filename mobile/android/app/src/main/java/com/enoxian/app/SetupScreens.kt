package com.enoxian.app

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.enoxian_mobile.Paired

@Composable
fun PairScreen(model: AppModel, back: () -> Unit, home: () -> Unit) {
    val step by model.pairing.collectAsStateWithLifecycle()
    var words by rememberSaveable { mutableStateOf("") }
    var server by rememberSaveable { mutableStateOf("") }
    // Leaving the screen, in whatever way, ends the pairing.
    DisposableEffect(model) { onDispose { model.resetPairing() } }
    Page(stringResource(R.string.pair_title), back) { modifier ->
        Form(modifier) {
            when (val now = step) {
                PairStep.Words -> {
                    Text(stringResource(R.string.pair_steps))
                    OutlinedTextField(
                        words,
                        { words = it },
                        Modifier.fillMaxWidth(),
                        label = { Text(stringResource(R.string.pair_words)) },
                        keyboardOptions = KeyboardOptions(
                            capitalization = KeyboardCapitalization.None,
                            // The words are English whatever the phone's language.
                            keyboardType = KeyboardType.Ascii,
                        ),
                    )
                    OutlinedTextField(
                        server,
                        { server = it },
                        Modifier.fillMaxWidth(),
                        label = { Text(stringResource(R.string.pair_server)) },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    )
                    Button(
                        { model.startPairing(words, server) },
                        Modifier.fillMaxWidth(),
                        enabled = words.isNotBlank(),
                    ) { Text(stringResource(R.string.pair_start)) }
                }
                PairStep.Looking -> Waiting(R.string.pair_looking)
                PairStep.Waiting -> Waiting(R.string.pair_waiting)
                is PairStep.Compare -> {
                    Text(stringResource(R.string.pair_compare))
                    Text(
                        now.number,
                        style = MaterialTheme.typography.displayMedium,
                        fontFamily = FontFamily.Monospace,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        stringResource(R.string.pair_compare_hint),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Button({ model.confirmPairing(now.pairing) }, Modifier.fillMaxWidth()) {
                        Text(stringResource(R.string.pair_same))
                    }
                    OutlinedButton(back, Modifier.fillMaxWidth()) {
                        Text(stringResource(R.string.cancel))
                    }
                }
                is PairStep.Done -> {
                    Text(now.paired.summary(), style = MaterialTheme.typography.titleMedium)
                    Button(home, Modifier.fillMaxWidth()) {
                        Text(stringResource(R.string.circles_title))
                    }
                }
            }
        }
    }
}

@Composable
private fun Paired.summary(): String = when {
    !linked -> stringResource(R.string.pair_unlinked, joined.toInt())
    failed > 0u -> stringResource(R.string.pair_partly, joined.toInt(), failed.toInt())
    else -> stringResource(R.string.pair_done, joined.toInt())
}

@Composable
private fun Waiting(text: Int) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
        Text(stringResource(text))
    }
}

@Composable
fun JoinScreen(model: AppModel, tapped: String, back: () -> Unit, home: () -> Unit) {
    val identity by model.identity.collectAsStateWithLifecycle()
    val busy by model.busy.collectAsStateWithLifecycle()
    // Without a name of its own yet, the user is asked for one.
    val named = identity?.userName != null
    var name by rememberSaveable { mutableStateOf("") }
    var invite by rememberSaveable(tapped) { mutableStateOf(tapped) }
    Page(stringResource(R.string.join_title), back) { modifier ->
        Form(modifier) {
            if (!named) {
                OutlinedTextField(
                    name,
                    { name = it },
                    Modifier.fillMaxWidth(),
                    label = { Text(stringResource(R.string.join_name)) },
                    singleLine = true,
                )
            }
            OutlinedTextField(
                invite,
                { invite = it },
                Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.join_link)) },
                placeholder = { Text("enoxian://") },
                maxLines = 5,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
            )
            Button(
                { model.join(name.takeIf { !named }, invite, home) },
                Modifier.fillMaxWidth(),
                enabled = !busy && invite.isNotBlank() && (named || name.isNotBlank()),
            ) { Text(stringResource(if (busy) R.string.joining else R.string.join_start)) }
        }
    }
}

@Composable
fun SettingsScreen(model: AppModel, back: () -> Unit, go: (Screen) -> Unit) {
    val identity by model.identity.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val version = remember {
        context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()
    }
    Page(stringResource(R.string.settings_title), back) { modifier ->
        Form(modifier) {
            val me = identity ?: return@Form
            Line(R.string.settings_name, me.userName ?: "–")
            Line(R.string.settings_device, me.deviceName)
            Line(
                R.string.settings_identity,
                stringResource(
                    if (me.linked) R.string.settings_linked else R.string.settings_unlinked,
                ),
            )
            me.fingerprint?.let { Line(R.string.settings_fingerprint, it, mono = true) }
            Line(R.string.settings_version, version)
            if (!me.linked) {
                OutlinedButton({ go(Screen.Pair) }, Modifier.fillMaxWidth()) {
                    Text(stringResource(R.string.pair_action))
                }
            }
        }
    }
}

@Composable
private fun Line(label: Int, value: String, mono: Boolean = false) {
    Text(
        stringResource(label),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Text(value, fontFamily = if (mono) FontFamily.Monospace else null)
    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
}

@Composable
fun LeaveDialog(circle: String, leave: () -> Unit, dismiss: () -> Unit) {
    AlertDialog(
        onDismissRequest = dismiss,
        title = { Text(stringResource(R.string.leave_title, circle)) },
        text = { Text(stringResource(R.string.leave_body)) },
        confirmButton = {
            TextButton({ dismiss(); leave() }) {
                Text(stringResource(R.string.leave), color = MaterialTheme.colorScheme.error)
            }
        },
        dismissButton = { TextButton(dismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
