package com.enoxian.app

import android.content.Context

/** The one call into the core that UniFFI cannot carry: handing it Android's Context. */
object Native {
    init {
        System.loadLibrary("enoxian_mobile")
    }

    @JvmStatic
    external fun install(context: Context)
}
