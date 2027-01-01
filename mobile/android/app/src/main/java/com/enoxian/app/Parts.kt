package com.enoxian.app

import android.text.format.DateUtils
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import uniffi.enoxian_mobile.Circle
import uniffi.enoxian_mobile.Standing

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Page(
    title: String,
    back: (() -> Unit)? = null,
    subtitle: String? = null,
    actions: @Composable RowScope.() -> Unit = {},
    content: @Composable (Modifier) -> Unit,
) {
    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Column {
                        Text(
                            title,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            fontSize = 18.sp,
                            fontWeight = FontWeight.SemiBold,
                        )
                        if (subtitle != null) {
                            Text(
                                subtitle,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                },
                navigationIcon = {
                    if (back != null) {
                        IconButton(back) {
                            Icon(
                                Icons.AutoMirrored.Filled.ArrowBack,
                                stringResource(R.string.back),
                            )
                        }
                    }
                },
                actions = actions,
            )
        },
    ) { inner -> content(Modifier.padding(inner).fillMaxSize()) }
}

/** A page of fields and text that scrolls out of the keyboard's way. */
@Composable
fun Form(modifier: Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier.imePadding().verticalScroll(rememberScrollState()).padding(20.dp),
        verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(16.dp),
        content = content,
    )
}

/** A name's first letter on a plate. Agents get the inverse of people. */
@Composable
fun Avatar(name: String, agent: Boolean, modifier: Modifier = Modifier) {
    val colors = MaterialTheme.colorScheme
    Box(
        modifier.size(36.dp).background(
            if (agent) colors.primary else colors.primaryContainer,
            RoundedCornerShape(10.dp),
        ),
        Alignment.Center,
    ) {
        Text(
            name.take(1).uppercase(),
            color = if (agent) colors.onPrimary else colors.onPrimaryContainer,
            fontWeight = FontWeight.SemiBold,
        )
    }
}

@Composable
fun Dot(color: Color, modifier: Modifier = Modifier) {
    Box(modifier.size(8.dp).background(color, CircleShape))
}

@Composable
fun Circle.title(): String = if (personal) stringResource(R.string.personal_circle) else name

@Composable
fun Circle.status(): String = when (standing) {
    Standing.CONNECTING -> stringResource(R.string.standing_connecting)
    Standing.WAITING -> stringResource(R.string.standing_waiting)
    Standing.REMOVED -> stringResource(R.string.standing_removed)
    Standing.MEMBER ->
        if (connected == 0u) {
            stringResource(R.string.standing_alone)
        } else {
            stringResource(R.string.standing_online, connected.toInt())
        }
}

/** The time today, else the date. */
@Composable
fun shortTime(seconds: Long): String {
    val millis = seconds * 1000
    val format = if (DateUtils.isToday(millis)) {
        DateUtils.FORMAT_SHOW_TIME
    } else {
        DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_ALL
    }
    return DateUtils.formatDateTime(LocalContext.current, millis, format)
}
