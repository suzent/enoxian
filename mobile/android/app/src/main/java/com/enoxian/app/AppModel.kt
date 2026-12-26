package com.enoxian.app

import android.content.SharedPreferences
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.enoxian_mobile.Channel
import uniffi.enoxian_mobile.Circle
import uniffi.enoxian_mobile.CoreException
import uniffi.enoxian_mobile.Identity
import uniffi.enoxian_mobile.Member
import uniffi.enoxian_mobile.Message
import uniffi.enoxian_mobile.Paired
import uniffi.enoxian_mobile.Pairing

/** The conversation on screen. [channel] is null for #general. */
data class Place(val circle: String, val channel: String? = null)

data class Conversation(
    val place: Place,
    val channels: List<Channel>,
    val messages: List<Message>,
    val members: List<Member>,
)

sealed interface PairStep {
    data object Words : PairStep
    data object Looking : PairStep
    data class Compare(val pairing: Pairing, val number: String) : PairStep
    data object Waiting : PairStep
    data class Done(val paired: Paired) : PairStep
}

/** What the screens show, read from the core again whenever it says something changed. */
class AppModel(private val core: Core, private val prefs: SharedPreferences) : ViewModel() {
    private val _identity = MutableStateFlow<Identity?>(null)
    val identity: StateFlow<Identity?> = _identity.asStateFlow()

    /** Null until they were read once. */
    private val _circles = MutableStateFlow<List<Circle>?>(null)
    val circles: StateFlow<List<Circle>?> = _circles.asStateFlow()

    private val _conversation = MutableStateFlow<Conversation?>(null)
    val conversation: StateFlow<Conversation?> = _conversation.asStateFlow()

    private val _pairing = MutableStateFlow<PairStep>(PairStep.Words)
    val pairing: StateFlow<PairStep> = _pairing.asStateFlow()

    private val _busy = MutableStateFlow(false)
    val busy: StateFlow<Boolean> = _busy.asStateFlow()

    /** Failures to tell the user about, in the core's words. */
    val failures = MutableSharedFlow<String>(
        extraBufferCapacity = 4,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )

    /** When each Circle was last looked at, in Unix seconds. */
    private val _seen = MutableStateFlow(
        prefs.all.mapNotNull { (key, value) -> (value as? Long)?.let { key to it } }.toMap(),
    )
    val seen: StateFlow<Map<String, Long>> = _seen.asStateFlow()

    private val place = MutableStateFlow<Place?>(null)
    private val again = MutableSharedFlow<Unit>(
        replay = 1,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )

    init {
        again.tryEmit(Unit)
        viewModelScope.launch {
            combine(merge(core.changes, again), place) { _, place -> place }.collectLatest { place ->
                // Who is connected changes without a word from the core.
                while (true) {
                    refresh(place)
                    delay(PEOPLE_AGE_MS)
                }
            }
        }
    }

    private suspend fun refresh(place: Place?) = quietly {
        val enoxian = core.enoxian
        withContext(Dispatchers.IO) {
            _identity.value = enoxian.identity()
            if (place != null) {
                // The Circle may be starting; what was read before stays until then.
                val shown = quietly {
                    Conversation(
                        place,
                        enoxian.channels(place.circle),
                        enoxian.messages(place.circle, place.channel, MESSAGES),
                        enoxian.members(place.circle),
                    )
                }
                if (shown != null) {
                    _conversation.value = shown
                    markSeen(place.circle)
                }
            }
            _circles.value = enoxian.circles()
        }
    }

    /** Run [work]; on a failure answer null, since the next refresh tries again. */
    private inline fun <T> quietly(work: () -> T): T? = try {
        work()
    } catch (_: CoreException) {
        null
    }

    private fun markSeen(circle: String) {
        val now = System.currentTimeMillis() / 1000
        prefs.edit().putLong(circle, now).apply()
        _seen.update { it + (circle to now) }
    }

    fun show(next: Place?) {
        if (_conversation.value?.place != next) _conversation.value = null
        place.value = next
    }

    /** Run something the user asked for. Answers whether it worked. */
    private suspend fun attempt(work: suspend () -> Unit): Boolean = try {
        _busy.value = true
        withContext(Dispatchers.IO) { work() }
        true
    } catch (stop: CancellationException) {
        throw stop
    } catch (error: CoreException) {
        failures.tryEmit(error.message.orEmpty())
        false
    } finally {
        _busy.value = false
        again.tryEmit(Unit)
    }

    fun join(name: String?, invite: String, done: () -> Unit) {
        viewModelScope.launch {
            val joined = attempt {
                name?.let { core.enoxian.setUserName(it) }
                core.enoxian.join(invite)
            }
            if (joined) done()
        }
    }

    fun leave(circle: String, done: () -> Unit) {
        viewModelScope.launch {
            if (attempt { core.enoxian.leave(circle) }) {
                prefs.edit().remove(circle).apply()
                done()
            }
        }
    }

    suspend fun send(place: Place, text: String, replyTo: String?): Boolean = attempt {
        core.enoxian.send(place.circle, place.channel, text, replyTo)
    }

    private var pairingJob: kotlinx.coroutines.Job? = null

    fun startPairing(words: String, server: String) {
        _pairing.value = PairStep.Looking
        pairingJob = viewModelScope.launch {
            var found: Pairing? = null
            val ok = attempt {
                found = core.enoxian.startPairing(words, server.trim().ifEmpty { null })
            }
            _pairing.value = found?.takeIf { ok }
                ?.let { PairStep.Compare(it, it.confirmationNumber()) }
                ?: PairStep.Words
        }
    }

    /** Only after the user said the numbers match. */
    fun confirmPairing(pairing: Pairing) {
        _pairing.value = PairStep.Waiting
        pairingJob = viewModelScope.launch {
            var paired: Paired? = null
            attempt { paired = core.enoxian.finishPairing(pairing) }
            _pairing.value = paired?.let(PairStep::Done) ?: PairStep.Words
        }
    }

    fun resetPairing() {
        pairingJob?.cancel()
        (_pairing.value as? PairStep.Compare)?.pairing?.close()
        _pairing.value = PairStep.Words
    }

    private companion object {
        const val PEOPLE_AGE_MS = 10_000L
        const val MESSAGES = 300u
    }
}
