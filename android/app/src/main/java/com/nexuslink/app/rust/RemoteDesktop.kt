package com.nexuslink.app.rust

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.flow.update
import org.json.JSONObject
import java.util.UUID

internal enum class DesktopPhase { CONNECTING, SHARING, ENDED }

internal data class DesktopSession(
    val id: String,
    val phase: DesktopPhase = DesktopPhase.CONNECTING,
    val message: String = "",
    val frame: DesktopFrame? = null,
    val displayRevision: Int = 0,
)

internal data class DesktopDisplay(
    val index: Int,
    val name: String,
    val width: Int,
    val height: Int,
    val primary: Boolean,
)

internal class DesktopFrame(
    val sequence: Long,
    val jpeg: ByteArray?,
    val display: Int,
)

internal object RemoteDesktop {
    private val _session = MutableStateFlow<DesktopSession?>(null)
    val session = _session.asStateFlow()
    private val _displays = MutableStateFlow<List<DesktopDisplay>>(emptyList())
    val displays = _displays.asStateFlow()
    private val _selectedDisplay = MutableStateFlow(0)
    val selectedDisplay = _selectedDisplay.asStateFlow()
    // All sends come from the viewer on the main thread.
    private var sequence = 0L

    fun requestDisplays() {
        sendControl("desktop_displays_request")
    }

    fun selectDisplay(display: Int) {
        val changed = _selectedDisplay.value != display
        _selectedDisplay.value = display
        _session.value?.takeIf { it.phase == DesktopPhase.SHARING }?.let { current ->
            if (changed) {
                _session.update { active ->
                    active?.takeIf { it.id == current.id }?.copy(
                        frame = null,
                        displayRevision = active.displayRevision + 1,
                    ) ?: active
                }
            }
            send("desktop_select_display", current.id, JSONObject().put("display", display))
        }
    }

    fun start(code: String? = null) {
        val current = _session.value
        if (current != null && current.phase != DesktopPhase.ENDED) return
        val newSession = DesktopSession(UUID.randomUUID().toString())
        if (_session.compareAndSet(current, newSession)) {
            val payload = JSONObject().apply {
                if (code != null) put("code", code)
                put("display", _selectedDisplay.value)
            }
            send("desktop_start", newSession.id, payload)
        }
    }

    fun stop() {
        val current = _session.getAndUpdate { null } ?: return
        if (current.phase != DesktopPhase.ENDED) send("desktop_stop", current.id)
    }

    fun fail(id: String, phase: DesktopPhase, message: String) {
        val previous = _session.getAndUpdate { current ->
            if (current?.id == id && current.phase == phase) DesktopSession(id, DesktopPhase.ENDED, message)
            else current
        }
        if (previous?.id == id && previous.phase == phase) send("desktop_stop", id)
    }

    fun requestFrame(id: String): Long? =
        if (isSharing(id)) send("desktop_frame_request", id) else null

    fun input(id: String, kind: String, fields: JSONObject.() -> Unit = {}) {
        if (isSharing(id)) send("desktop_input", id, JSONObject().put("kind", kind).apply(fields))
    }

    private fun isSharing(id: String): Boolean {
        val current = _session.value
        return current?.id == id && current.phase == DesktopPhase.SHARING
    }

    private fun send(type: String, id: String, payload: JSONObject = JSONObject()): Long =
        sendCommand(type, payload.put("session_id", id))

    private fun sendControl(type: String): Long = sendCommand(type, JSONObject())

    private fun sendCommand(type: String, payload: JSONObject): Long {
        val commandSequence = ++sequence
        RustBridge.sendMessage(type, payload.put("sequence", commandSequence))
        return commandSequence
    }

    fun onStatus(id: String, status: String, message: String) {
        _session.update { current ->
            if (current?.id != id || current.phase == DesktopPhase.ENDED) return@update current
            when (status) {
                "sharing" -> current.copy(phase = DesktopPhase.SHARING)
                "ended" -> DesktopSession(id, DesktopPhase.ENDED, message)
                else -> current
            }
        }
    }

    fun onDisplays(json: String) {
        try {
            val root = JSONObject(json)
            val list = buildList {
                val array = root.optJSONArray("displays") ?: return@buildList
                for (index in 0 until array.length()) {
                    val item = array.optJSONObject(index) ?: continue
                    add(
                        DesktopDisplay(
                            index = item.optInt("index", index),
                            name = item.optString("name", "Display ${index + 1}"),
                            width = item.optInt("width"),
                            height = item.optInt("height"),
                            primary = item.optBoolean("primary"),
                        )
                    )
                }
            }
            if (list.isNotEmpty()) {
                _displays.value = list
            }
            val selected = root.optInt("selected", _selectedDisplay.value)
            if (_selectedDisplay.value != selected) {
                _selectedDisplay.value = selected
                _session.update { current ->
                    current?.copy(
                        frame = null,
                        displayRevision = current.displayRevision + 1,
                    )
                }
            }
        } catch (_: Exception) {
        }
    }

    fun onFrame(id: String, sequence: Long, jpeg: ByteArray?, display: Int = 0) {
        _session.update { current ->
            if (current?.id == id && current.phase == DesktopPhase.SHARING &&
                sequence > (current.frame?.sequence ?: 0L)
            ) {
                current.copy(frame = DesktopFrame(sequence, jpeg, display))
            } else current
        }
    }
}
