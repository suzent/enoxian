package com.enoxian.app

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.enoxian_mobile.Circle

@Composable
fun HomeScreen(model: AppModel, go: (Screen) -> Unit) {
    val circles by model.circles.collectAsStateWithLifecycle()
    val identity by model.identity.collectAsStateWithLifecycle()
    val seen by model.seen.collectAsStateWithLifecycle()
    val known = circles ?: return
    if (known.isEmpty() && identity?.linked != true) {
        Welcome(go)
        return
    }
    Page(
        stringResource(R.string.circles_title),
        actions = {
            var adding by remember { mutableStateOf(false) }
            Box {
                IconButton({ adding = true }) {
                    Icon(Icons.Default.Add, stringResource(R.string.add))
                }
                DropdownMenu(adding, { adding = false }) {
                    DropdownMenuItem(
                        { Text(stringResource(R.string.join_action)) },
                        { adding = false; go(Screen.Join()) },
                    )
                    if (identity?.linked == false) {
                        DropdownMenuItem(
                            { Text(stringResource(R.string.pair_action)) },
                            { adding = false; go(Screen.Pair) },
                        )
                    }
                }
            }
            IconButton({ go(Screen.Settings) }) {
                Icon(Icons.Default.Settings, stringResource(R.string.settings_title))
            }
        },
    ) { modifier ->
        if (known.isEmpty()) {
            Box(modifier, Alignment.Center) {
                Text(
                    stringResource(R.string.circles_empty),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else {
            LazyColumn(modifier) {
                items(known, key = { it.id }) { circle ->
                    CircleRow(circle, seen[circle.id] ?: 0) { go(Screen.Chat(circle.id)) }
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                }
            }
        }
    }
}

@Composable
private fun CircleRow(circle: Circle, seen: Long, open: () -> Unit) {
    val last = circle.last
    val unread = last != null && !last.mine && last.sentAt > seen
    Row(
        Modifier.fillMaxWidth().clickable(onClick = open).padding(16.dp, 14.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Avatar(circle.title(), agent = false)
        Column(Modifier.weight(1f)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    circle.title(),
                    Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    fontWeight = if (unread) FontWeight.Bold else FontWeight.Medium,
                )
                if (last != null) {
                    Text(
                        shortTime(last.sentAt),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    if (last != null) "${last.sender}: ${last.preview()}" else circle.status(),
                    Modifier.weight(1f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (unread) Dot(MaterialTheme.colorScheme.tertiary, Modifier.padding(start = 8.dp))
            }
        }
    }
}

@Composable
private fun Welcome(go: (Screen) -> Unit) {
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.Bottom),
    ) {
        Text(
            stringResource(R.string.welcome_title),
            style = MaterialTheme.typography.headlineMedium,
            fontWeight = FontWeight.SemiBold,
        )
        Text(
            stringResource(R.string.welcome_body),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Spacer(Modifier.height(24.dp))
        Way(R.string.pair_action, R.string.pair_hint) { go(Screen.Pair) }
        Way(R.string.join_action, R.string.join_hint) { go(Screen.Join()) }
    }
}

@Composable
private fun Way(title: Int, hint: Int, take: () -> Unit) {
    Card(take, Modifier.fillMaxWidth()) {
        Column(Modifier.padding(18.dp), Arrangement.spacedBy(4.dp)) {
            Text(stringResource(title), fontWeight = FontWeight.SemiBold)
            Text(
                stringResource(hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
