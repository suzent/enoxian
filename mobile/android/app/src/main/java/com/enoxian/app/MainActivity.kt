package com.enoxian.app

import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.flow.MutableStateFlow

class MainActivity : ComponentActivity() {
    /** An invite link the user tapped elsewhere, until the join screen has it. */
    private val invite = MutableStateFlow<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) invite.value = intent.dataString
        val app = application as EnoxianApp
        setContent {
            EnoxianTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    val core by produceState<Result<Core>?>(null) {
                        value = runCatching { app.core.await() }
                    }
                    core?.onSuccess { opened ->
                        val model = viewModel {
                            AppModel(opened, app.getSharedPreferences("seen", Context.MODE_PRIVATE))
                        }
                        App(model, invite)
                    }?.onFailure { error ->
                        Box(Modifier.fillMaxSize().padding(32.dp), Alignment.Center) {
                            Text(stringResource(R.string.core_failed, error.message.orEmpty()))
                        }
                    }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.dataString?.let { invite.value = it }
    }
}
