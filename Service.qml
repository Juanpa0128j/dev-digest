import QtQuick
import Quickshell
import Quickshell.Io

// Headless source of truth for Dev Digest: owns the NDJSON socket link to the
// core, its reconnect policy, and the snapshot the bar and popup read.
Item {
  id: root

  visible: false
  width: 0
  height: 0

  property var shell: null
  property var manifest: null
  property var pluginRegistry: null
  property var barWidgetRegistry: null

  readonly property string pluginId: "jp.devdigest"
  readonly property string home: Quickshell.env("HOME") || ""
  readonly property string runtimeDir: Quickshell.env("XDG_RUNTIME_DIR") || "/tmp"
  readonly property string socketPath: runtimeDir + "/devdigest.sock"
  readonly property string binPath: {
    var override = Quickshell.env("DEVDIGEST_BIN")
    return override ? String(override) : root.home + "/.local/bin/devdigest-core"
  }
  readonly property string pluginDir: String(Qt.resolvedUrl("Service.qml"))
    .replace(/^file:\/\//, "").replace(/\/Service\.qml$/, "")

  // Public state, written only from the core's answers.
  property bool connected: false
  property int due: 0
  property int unread: 0
  property int staleSec: 0
  property string coreVersion: ""
  property string lastError: ""
  property bool coreBuilt: false
  property int newPerDay: 3
  onNewPerDayChanged: { root.refresh(); root.loadNext() }
  // The next queued card's headline, for the panel's teaser.
  property string nextConcept: ""
  property string nextTrack: ""

  property int nextId: 0
  property int lastId: 0
  property string lastMethod: ""
  // id -> method, so a reply is attributed to the request that caused it even
  // when the user asks for something while the handshake is still in flight.
  property var pending: ({})
  // id -> function(msg) for callers that need the whole reply, such as the
  // lesson reader. Cleared on disconnect: those replies will never arrive.
  property var listeners: ({})
  property bool connecting: false
  property bool spawnPending: false
  property int backoffMs: 1000

  function request(method, params, callback) {
    root.nextId += 1
    var id = root.nextId
    root.lastId = id
    root.lastMethod = String(method)
    root.pending[id] = String(method)
    if (typeof callback === "function") root.listeners[id] = callback
    socket.write(JSON.stringify({ v: 1, id: id, method: method, params: params || {} }) + "\n")
    socket.flush()
    return id
  }

  function handleLine(line) {
    var msg = null
    try { msg = JSON.parse(String(line)) } catch (e) { console.warn("devdigest: unparseable line: " + line); return }
    if (!msg || typeof msg !== "object") return
    if (msg.event !== undefined) { console.warn("devdigest: ignoring event " + String(msg.event)); return }

    var method = root.pending[msg.id]
    if (method !== undefined) delete root.pending[msg.id]
    else if (msg.id === root.lastId) method = root.lastMethod
    else method = ""

    var listener = root.listeners[msg.id]
    if (listener !== undefined) delete root.listeners[msg.id]

    if (msg.ok === false) {
      var err = msg.error
      var code = err && typeof err === "object" ? String(err.code || "") : ""
      if (method === "lesson.next" && code === "no_lessons") {
        root.nextConcept = ""
        root.nextTrack = ""
      } else {
        root.lastError = err && typeof err === "object"
          ? String(err.message || err.code || "request failed")
          : String(err || "request failed")
      }
      if (listener) listener(msg)
      return
    }
    if (msg.ok !== true) {
      if (listener) listener(msg)
      return
    }

    var result = msg.result && typeof msg.result === "object" ? msg.result : ({})
    if (method === "hello") {
      root.coreBuilt = true
      root.coreVersion = String(result.version || "")
      root.connected = true
      root.lastError = ""
      root.backoffMs = 1000
      reconnectTimer.stop()
      handshakeGuard.stop()
      root.refresh()
      root.loadNext()
    } else if (method === "state.get") {
      root.due = Math.max(0, parseInt(result.due, 10) || 0)
      root.unread = Math.max(0, parseInt(result.unread, 10) || 0)
      root.staleSec = Math.max(0, parseInt(result.stale_sec, 10) || 0)
    } else if (method === "lesson.next") {
      var card = result.card && typeof result.card === "object" ? result.card : ({})
      root.nextConcept = String(card.concept || "")
      root.nextTrack = String(card.track || "")
    }

    if (listener) listener(msg)
  }

  function refresh() {
    if (root.connected) root.request("state.get", { new_per_day: root.newPerDay })
  }

  function loadNext() {
    if (root.connected) root.request("lesson.next", { new_per_day: root.newPerDay })
  }

  // Connect first; start the binary only after a failed connect. A stale
  // socket file survives a killed daemon and still answers `test -S`, so the
  // file's existence is never treated as proof that the core is alive.
  function attempt() {
    if (root.connected || root.connecting) return
    root.connecting = true
    socket.connected = true
    handshakeGuard.restart()
  }

  function onTransportDown() {
    root.connected = false
    root.pending = ({})
    root.listeners = ({})
    if (root.connecting) {
      root.connecting = false
      root.startCore()
      return
    }
    root.armReconnect()
  }

  function startCore() {
    if (coreProcess.running) { root.armReconnect(); return }
    root.spawnPending = true
    coreProcess.command = [root.binPath, "--socket", root.socketPath,
      "--corpus", root.pluginDir + "/corpus", "--idle-exit", "90"]
    coreProcess.running = true
    root.armReconnect()
  }

  function armReconnect() {
    if (reconnectTimer.running) return
    reconnectTimer.interval = root.backoffMs
    reconnectTimer.restart()
    root.backoffMs = Math.min(15000, root.backoffMs * 2)
  }

  function reportMissingCore() {
    root.coreBuilt = false
    root.lastError = "devdigest-core not built. Run ./install in the plugin folder."
  }

  Socket {
    id: socket
    path: root.socketPath
    connected: false
    parser: SplitParser {
      splitMarker: "\n"
      onRead: function(line) { root.handleLine(line) }
    }

    onConnectionStateChanged: {
      if (socket.connected) {
        root.connecting = false
        root.spawnPending = false
        root.request("hello", {})
      } else {
        root.onTransportDown()
      }
    }
    onError: function(error) { root.onTransportDown() }
  }

  Timer {
    id: reconnectTimer
    interval: root.backoffMs
    repeat: false
    onTriggered: root.attempt()
  }

  // The core answers hello in milliseconds. A link still silent after two
  // seconds means the binary failed to start or the socket is a leftover.
  Timer {
    id: handshakeGuard
    interval: 2000
    repeat: false
    onTriggered: {
      if (root.connected) return
      root.connecting = false
      if (root.spawnPending) {
        root.spawnPending = false
        root.reportMissingCore()
      } else if (root.lastError === "") {
        root.lastError = "devdigest-core is not answering."
      }
      if (socket.connected) socket.connected = false
      root.armReconnect()
    }
  }

  Process {
    id: coreProcess
    running: false
    command: []
    onExited: function(exitCode) {
      root.connected = false
      root.connecting = false
      root.spawnPending = false
      if (exitCode !== 0 && !root.coreBuilt) root.reportMissingCore()
      root.armReconnect()
    }
  }

  Component.onCompleted: root.attempt()
}
