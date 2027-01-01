package com.enoxian.app

import java.io.File
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import uniffi.enoxian_mobile.Enoxian
import uniffi.enoxian_mobile.Listener

/** The Rust core, and word of what changed in it. */
class Core private constructor(val enoxian: Enoxian, val changes: SharedFlow<Unit>) {
    private class Changes : Listener {
        val flow = MutableSharedFlow<Unit>(
            extraBufferCapacity = 1,
            onBufferOverflow = BufferOverflow.DROP_OLDEST,
        )

        override fun circleChanged(circleId: String) {
            flow.tryEmit(Unit)
        }

        override fun circlesChanged() {
            flow.tryEmit(Unit)
        }
    }

    companion object {
        fun open(folder: File, deviceName: String): Core {
            folder.mkdirs()
            val changes = Changes()
            return Core(Enoxian.open(folder.path, deviceName, changes), changes.flow)
        }
    }
}
