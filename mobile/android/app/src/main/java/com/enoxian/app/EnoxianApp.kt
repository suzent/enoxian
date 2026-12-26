package com.enoxian.app

import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.provider.Settings
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.launch

/** Runs the core for as long as the process lives, so Circles stay connected between screens. */
class EnoxianApp : Application() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    lateinit var core: Deferred<Core>
        private set

    override fun onCreate() {
        super.onCreate()
        core = scope.async {
            Native.install(this@EnoxianApp)
            Core.open(filesDir.resolve("enoxian"), deviceName())
        }
        // Android tells apps about network changes, not the libraries in them.
        getSystemService(ConnectivityManager::class.java)
            .registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) = reconnect()
            })
        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) = reconnect()

            override fun onStop(owner: LifecycleOwner) {
                scope.launch { runCatching { core.await().enoxian.save() } }
            }
        })
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    private fun reconnect() {
        // Before it has opened there is nothing to reconnect.
        if (core.isCompleted && core.getCompletionExceptionOrNull() == null) {
            scope.launch { core.await().enoxian.reconnect() }
        }
    }

    private fun deviceName(): String =
        Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL
}
