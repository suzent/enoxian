package com.enoxian.app

import android.content.ClipData
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Person
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SuggestionChip
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.mikepenz.markdown.m3.Markdown
import com.mikepenz.markdown.m3.markdownTypography
import kotlinx.coroutines.launch
import uniffi.enoxian_mobile.Agent
import uniffi.enoxian_mobile.Member
import uniffi.enoxian_mobile.Message
import uniffi.enoxian_mobile.Standing

/** Consecutive messages of one sender within this time share a heading. */
private const val SAME_BREATH_SECS = 300

fun Message.preview(): String =
    text.lineSequence().firstOrNull { it.isNotBlank() }?.trim()
        ?: attachments.joinToString()

@Composable
fun ChatScreen(model: AppModel, circleId: String, back: () -> Unit, go: (Screen) -> Unit) {
    var channel by rememberSaveable(circleId) { mutableStateOf<String?>(null) }
    val place = Place(circleId, channel)
    DisposableEffect(place) {
        model.show(place)
        onDispose { model.show(null) }
    }
    val circles by model.circles.collectAsStateWithLifecycle()
    val circle = circles?.find { it.id == circleId }
    val shown = model.conversation.collectAsStateWithLifecycle().value?.takeIf { it.place == place }

    var channels by remember(circleId) { mutableStateOf(shown?.channels.orEmpty()) }
    LaunchedEffect(shown) { shown?.let { channels = it.channels } }
    var replyTo by remember(place) { mutableStateOf<Message?>(null) }

    Page(
        circle?.title().orEmpty(),
        back,
        circle?.status(),
        actions = {
            IconButton({ go(Screen.Members(circleId)) }) {
                Icon(Icons.Default.Person, stringResource(R.string.members_title))
            }
        },
    ) { modifier ->
        Column(modifier.imePadding()) {
            if (channels.size > 1) {
                Row(
                    Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())
                        .padding(horizontal = 12.dp),
                    Arrangement.spacedBy(8.dp),
                ) {
                    channels.forEach {
                        FilterChip(it.id == channel, { channel = it.id }, { Text("#${it.name}") })
                    }
                }
            }
            Box(Modifier.weight(1f).fillMaxWidth()) {
                if (shown != null && shown.messages.isEmpty()) {
                    Text(
                        if (circle?.standing == Standing.MEMBER) {
                            stringResource(R.string.chat_empty)
                        } else {
                            circle?.status().orEmpty()
                        },
                        Modifier.align(Alignment.Center),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (shown != null) Messages(shown.messages) { replyTo = it }
            }
            // Until it is let in, nothing this device says would reach anyone.
            if (circle?.standing == Standing.MEMBER) {
                if (circle.connected == 0u) {
                    Text(
                        stringResource(R.string.chat_later),
                        Modifier.padding(16.dp, 4.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Composer(
                    place,
                    channels.find { it.id == channel }?.name ?: "general",
                    shown?.members.orEmpty().flatMap { it.agents },
                    replyTo,
                    { replyTo = null },
                    model::send,
                )
            }
        }
    }
}

@Composable
private fun Messages(messages: List<Message>, reply: (Message) -> Unit) {
    val list = rememberLazyListState()
    val byId = remember(messages) { messages.associateBy { it.id } }
    val newestFirst = remember(messages) { messages.asReversed() }
    // Follow the conversation, unless the user is reading further up.
    LaunchedEffect(messages.lastOrNull()?.id) {
        if (messages.lastOrNull()?.mine == true || list.firstVisibleItemIndex <= 1) {
            list.scrollToItem(0)
        }
    }
    LazyColumn(Modifier.fillMaxWidth(), list, reverseLayout = true) {
        itemsIndexed(newestFirst, key = { _, message -> message.id }) { index, message ->
            val before = newestFirst.getOrNull(index + 1)
            val goesOn = before != null && message.replyTo == null &&
                before.sender == message.sender && before.device == message.device &&
                before.fromAgent == message.fromAgent &&
                message.sentAt - before.sentAt < SAME_BREATH_SECS
            MessageRow(message, message.replyTo?.let(byId::get), !goesOn, reply)
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun MessageRow(
    message: Message,
    parent: Message?,
    heading: Boolean,
    reply: (Message) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val sender = if (message.fromSystem) stringResource(R.string.system_sender) else message.sender
    Row(
        Modifier.fillMaxWidth()
            .combinedClickable(onLongClick = { menu = true }, onClick = {})
            .padding(start = 16.dp, end = 16.dp, top = if (heading) 12.dp else 2.dp, bottom = 2.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        if (heading) {
            Avatar(sender, message.fromAgent || message.fromSystem)
        } else {
            Box(Modifier.size(36.dp, 1.dp))
        }
        Column(Modifier.weight(1f)) {
            if (heading) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(sender, fontWeight = FontWeight.SemiBold)
                    Text(
                        listOf(message.device, shortTime(message.sentAt))
                            .filter { it.isNotEmpty() }.joinToString(" · "),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        style = MaterialTheme.typography.bodySmall,
                        color = quiet,
                    )
                }
            }
            if (parent != null) {
                Text(
                    "↩ ${parent.sender}: ${parent.preview()}",
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall,
                    color = quiet,
                )
            }
            if (message.fromAgent) {
                // Agents answer in Markdown. Pictures in it are not fetched.
                Markdown(message.text, typography = chatTypography())
            } else if (message.text.isNotEmpty()) {
                Text(message.text)
            }
            message.attachments.forEach { name ->
                Text("📎 $name", style = MaterialTheme.typography.bodySmall, color = quiet)
            }
            DropdownMenu(menu, { menu = false }) {
                DropdownMenuItem(
                    { Text(stringResource(R.string.reply)) },
                    { menu = false; reply(message) },
                )
                DropdownMenuItem(
                    { Text(stringResource(R.string.copy)) },
                    {
                        menu = false
                        scope.launch {
                            clipboard.setClipEntry(
                                ClipEntry(ClipData.newPlainText(null, message.text)),
                            )
                        }
                    },
                )
            }
        }
    }
}

/** Markdown at the size of the conversation around it. */
@Composable
private fun chatTypography() = MaterialTheme.typography.run {
    markdownTypography(
        h1 = titleLarge,
        h2 = titleMedium,
        h3 = titleMedium,
        h4 = titleSmall,
        h5 = titleSmall,
        h6 = titleSmall,
    )
}

/** The `@…` being typed right before the cursor, if any. */
internal fun mentionAt(text: String, cursor: Int): String? {
    val word = text.take(cursor).takeLastWhile { !it.isWhitespace() }
    return word.takeIf { it.startsWith("@") }?.drop(1)
}

@Composable
private fun Composer(
    place: Place,
    channel: String,
    agents: List<Agent>,
    replyTo: Message?,
    dropReply: () -> Unit,
    send: suspend (Place, String, String?) -> Boolean,
) {
    var draft by rememberSaveable(place.circle, place.channel, stateSaver = TextFieldValue.Saver) {
        mutableStateOf(TextFieldValue())
    }
    var sending by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()

    val typed = mentionAt(draft.text, draft.selection.start)
    if (typed != null) {
        val fitting = agents.filter { it.mention.contains(typed, ignoreCase = true) }
            .filter { it.mention != typed }
        Row(
            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())
                .padding(horizontal = 12.dp),
            Arrangement.spacedBy(8.dp),
        ) {
            fitting.forEach { agent ->
                SuggestionChip(
                    {
                        val start = draft.selection.start - typed.length
                        val text = draft.text.replaceRange(
                            start,
                            draft.selection.start,
                            "${agent.mention} ",
                        )
                        draft = TextFieldValue(text, TextRange(start + agent.mention.length + 1))
                    },
                    { Text("@${agent.mention}") },
                )
            }
        }
    }
    if (replyTo != null) {
        Row(
            Modifier.fillMaxWidth().padding(start = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                stringResource(R.string.replying_to, replyTo.sender) + " · " + replyTo.preview(),
                Modifier.weight(1f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            IconButton(dropReply) { Icon(Icons.Default.Close, stringResource(R.string.cancel)) }
        }
    }
    Row(
        Modifier.fillMaxWidth().padding(12.dp, 8.dp),
        Arrangement.spacedBy(4.dp),
        Alignment.Bottom,
    ) {
        OutlinedTextField(
            draft,
            { draft = it },
            Modifier.weight(1f),
            placeholder = {
                Text(
                    stringResource(R.string.chat_placeholder, channel),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            },
            maxLines = 6,
            shape = RoundedCornerShape(20.dp),
        )
        IconButton(
            {
                val text = draft.text
                sending = true
                scope.launch {
                    // A message that did not go out stays in the field.
                    if (send(place, text, replyTo?.id)) {
                        if (draft.text == text) draft = TextFieldValue()
                        dropReply()
                    }
                    sending = false
                }
            },
            enabled = !sending && draft.text.isNotBlank(),
        ) { Icon(Icons.AutoMirrored.Filled.Send, stringResource(R.string.chat_send)) }
    }
}

@Composable
fun MembersScreen(model: AppModel, circleId: String, back: () -> Unit, home: () -> Unit) {
    val place = Place(circleId)
    DisposableEffect(place) {
        model.show(place)
        onDispose { model.show(null) }
    }
    val circles by model.circles.collectAsStateWithLifecycle()
    val circle = circles?.find { it.id == circleId }
    val conversation by model.conversation.collectAsStateWithLifecycle()
    val busy by model.busy.collectAsStateWithLifecycle()
    var leaving by remember { mutableStateOf(false) }
    Page(stringResource(R.string.members_title), back, circle?.title()) { modifier ->
        LazyColumn(modifier) {
            val members = conversation?.takeIf { it.place == place }?.members.orEmpty()
            itemsIndexed(members, key = { _, member -> member.peerId }) { _, member ->
                MemberRow(member)
            }
            item {
                OutlinedButton(
                    { leaving = true },
                    Modifier.fillMaxWidth().padding(16.dp),
                    enabled = !busy,
                ) {
                    Text(stringResource(R.string.leave), color = MaterialTheme.colorScheme.error)
                }
            }
        }
    }
    if (leaving) {
        LeaveDialog(circle?.title().orEmpty(), { model.leave(circleId, home) }) { leaving = false }
    }
}

@Composable
private fun MemberRow(member: Member) {
    val colors = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().padding(16.dp, 10.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Avatar(member.name, agent = false)
        Column(Modifier.weight(1f)) {
            Text(member.name, fontWeight = FontWeight.Medium)
            Text(
                listOfNotNull(
                    member.device.takeIf { it.isNotEmpty() },
                    if (member.thisDevice) stringResource(R.string.this_phone) else null,
                    if (member.admin) stringResource(R.string.admin) else null,
                    stringResource(if (member.online) R.string.online else R.string.offline),
                ).joinToString(" · "),
                style = MaterialTheme.typography.bodySmall,
                color = colors.onSurfaceVariant,
            )
            if (member.agents.isNotEmpty()) {
                Text(
                    stringResource(R.string.agents) + ": " +
                        member.agents.joinToString { it.name },
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.onSurfaceVariant,
                )
            }
        }
        Dot(
            if (member.online) colors.tertiary else colors.outline,
            Modifier.align(Alignment.CenterVertically),
        )
    }
}
