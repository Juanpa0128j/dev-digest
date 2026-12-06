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

  readonly property string pluginId: "io.github.juanpa0128j.dev-digest"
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
  property int inboxPending: 0
  property bool generatorReady: false
  property string generatorError: ""
  property int generationQueued: 0
  property int generationRunning: 0
  property bool generationActive: false
  property int staleSec: 0
  // Learning progress snapshot, used by the desktop dashboard.
  property int reviews7d: 0
  property int streakDays: 0
  // Pushed by the bar widget from its `desktop` setting.
  property bool desktopEnabled: false
  // Pushed by the bar widget; the daily reminder only runs when this is on.
  property bool notifyDaily: false
  property bool reminderInFlight: false
  // News snapshot. `unread` counts unseen items over the last 7 days.
  property var news: []
  property bool newsLoading: false
  property bool newsRefreshing: false
  property string newsError: ""
  property int newsEmptyRetries: 0
  // Guards the unread count against replies that were already in flight when
  // the panel cleared it with mark_seen.
  property int newsSeq: 0
  property int unreadClearSeq: 0
  property real unreadHoldUntil: 0
  property string coreVersion: ""
  property string lastError: ""
  property bool coreBuilt: false
  property int newPerDay: 3
  onNewPerDayChanged: { root.refresh(); root.loadNext() }
  onNotifyDailyChanged: if (root.notifyDaily) root.claimReminder()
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
    var hasListener = listener !== undefined
    if (hasListener) delete root.listeners[msg.id]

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
      root.loadNews(false)
      root.claimReminder()
    } else if (method === "state.get") {
      root.due = Math.max(0, parseInt(result.due, 10) || 0)
      // A state.get sent before the panel's mark_seen can land afterwards;
      // ignore its unread for a moment so it cannot resurrect the badge.
      if (Date.now() >= root.unreadHoldUntil)
        root.unread = Math.max(0, parseInt(result.unread, 10) || 0)
      root.staleSec = Math.max(0, parseInt(result.stale_sec, 10) || 0)
      root.reviews7d = Math.max(0, parseInt(result.reviews_7d, 10) || 0)
      root.streakDays = Math.max(0, parseInt(result.streak_days, 10) || 0)
      root.inboxPending = Math.max(0, parseInt(result.pending, 10) || 0)
      root.generationQueued = Math.max(0, parseInt(result.generation_queued, 10) || 0)
      root.generationRunning = result.generating === true ? 1 : 0
      root.generationActive = root.generationRunning > 0 || root.generationQueued > 0
      root.generatorReady = result.generator_ready === true
      root.generatorError = String(result.generator_error || "")
    } else if (method === "feed.list" && !hasListener) {
      root.applyNewsResult(result, false)
    } else if (method === "feed.refresh" && !hasListener) {
      root.applyRefreshResult(result)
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

  // A snapshot for j/k browsing. Older daemons fall back to a single card.
  function loadQueue(callback) {
    if (!root.connected) {
      if (callback) callback(null)
      return
    }
    root.request("lesson.queue", { new_per_day: root.newPerDay, limit: 50 }, function(reply) {
      if (!reply || reply.ok !== true) {
        var code = reply && reply.error ? String(reply.error.code || "") : ""
        if (code === "unknown_method") {
          root.request("lesson.next", { new_per_day: root.newPerDay }, function(next) {
            if (!next || next.ok !== true) {
              var nextCode = next && next.error ? String(next.error.code || "") : ""
              if (nextCode === "no_lessons") {
                root.lastError = ""
                if (callback) callback({ cards: [], due: 0, new_remaining: 0 })
              } else if (callback) callback(null)
              return
            }
            root.lastError = ""
            var card = next.result && next.result.card ? next.result.card : null
            if (callback) callback(card
              ? { cards: [card], due: next.result.due, new_remaining: next.result.new_remaining }
              : { cards: [], due: 0, new_remaining: 0 })
          })
          return
        }
        if (callback) callback(null)
        return
      }
      root.lastError = ""
      var result = reply.result && typeof reply.result === "object" ? reply.result : ({})
      if (callback) callback({
        cards: Array.isArray(result.cards) ? result.cards : [],
        due: result.due,
        new_remaining: result.new_remaining
      })
    })
  }

  // The core records the claim, so a restart cannot repeat today's reminder.
  function claimReminder() {
    if (!root.connected || !root.notifyDaily || root.reminderInFlight) return
    root.reminderInFlight = true
    root.request("reminder.claim", { new_per_day: root.newPerDay }, function(reply) {
      root.reminderInFlight = false
      if (!reply || reply.ok !== true) return
      var result = reply.result && typeof reply.result === "object" ? reply.result : ({})
      if (result.claimed === true)
        root.sendReminder(Math.max(0, parseInt(result.due, 10) || 0))
    })
  }

  function sendReminder(due) {
    if (due <= 0) return
    var body = due === 1 ? "1 lesson is due today" : due + " lessons are due today"
    Quickshell.execDetached([
      "omarchy-notification-send",
      "--app-name", "Dev Digest",
      "-g", "\u{f0219}",
      "-u", "low",
      "-t", "10000",
      "Dev Digest", body,
      "--exec", "omarchy-shell", "shell", "toggle", "io.github.juanpa0128j.dev-digest"
    ])
  }

  function replyError(reply, fallback) {
    var error = reply && reply.error ? reply.error : null
    var text = error ? String(error.message || error.code || "") : ""
    return text !== "" ? text : fallback
  }

  // Feed handling. `markSeen` is true only on panel open; the count in that
  // reply is the one from before clearing, so the local badge goes to zero.
  function loadNews(markSeen) {
    if (!root.connected) return
    var marking = markSeen === true
    root.newsLoading = true
    var seq = ++root.newsSeq
    if (marking) root.unreadClearSeq = seq
    root.request("feed.list", { limit: 30, mark_seen: marking }, function(reply) {
      var latest = seq === root.newsSeq
      if (latest) root.newsLoading = false
      if (!reply || reply.ok !== true) {
        if (latest) root.newsError = root.replyError(reply, "could not load news")
        return
      }
      var result = reply.result && typeof reply.result === "object" ? reply.result : ({})
      if (latest) {
        root.news = Array.isArray(result.items) ? result.items : []
        root.newsError = ""
        if (root.news.length > 0) {
          root.newsEmptyRetries = 0
        } else if (root.newsEmptyRetries < 3) {
          // The daemon's first refresh may still be in flight; retry briefly
          // instead of showing "No news yet" for a full minute.
          root.newsEmptyRetries += 1
          newsEmptyTimer.restart()
        }
      }
      if (marking) {
        root.unread = 0
        root.unreadHoldUntil = Date.now() + 5000
      } else if (seq > root.unreadClearSeq && Date.now() >= root.unreadHoldUntil) {
        root.unread = Math.max(0, parseInt(result.unread, 10) || 0)
      }
    })
  }

  // No-listener fallback for a feed.list reply that the service did not ask
  // for itself.
  function applyNewsResult(result, marking) {
    if (!result || typeof result !== "object") result = ({})
    root.news = Array.isArray(result.items) ? result.items : []
    if (marking === true) {
      root.unread = 0
      root.unreadHoldUntil = Date.now() + 5000
    } else if (Date.now() >= root.unreadHoldUntil) {
      root.unread = Math.max(0, parseInt(result.unread, 10) || 0)
    }
    root.newsError = ""
  }

  // A headline was opened. The core records the item and schedules a recall
  // card for tomorrow; a repeat call is a no-op.
  function touchItem(itemId) {
    if (!root.connected || !itemId) return
    root.request("feed.touch", { item_id: String(itemId) })
  }

  function generate(callback) {
    if (!root.connected || !root.generatorReady) {
      if (callback) callback(null)
      return
    }
    root.generatorError = ""
    root.request("generate.run", {}, function(reply) {
      if (!reply || reply.ok !== true) {
        root.generatorError = root.replyError(reply, "could not start generation")
      } else {
        root.generationQueued = Math.max(1, root.generationQueued + 1)
        root.generationActive = true
      }
      if (callback) callback(reply)
    })
  }

  function cancelGeneration(callback) {
    if (!root.connected) {
      if (callback) callback(0)
      return
    }
    root.request("generate.cancel", {}, function(reply) {
      var cancelled = reply && reply.ok === true && reply.result
        ? Math.max(0, parseInt(reply.result.cancelled, 10) || 0) : 0
      if (cancelled > 0) {
        root.generationQueued = Math.max(0, root.generationQueued - cancelled)
        root.generationActive = root.generationRunning > 0 || root.generationQueued > 0
      }
      if (callback) callback(cancelled)
    })
  }

  function loadInbox(callback) {
    if (!root.connected) {
      if (callback) callback(null)
      return
    }
    root.request("inbox.list", { limit: 30 }, function(reply) {
      if (!reply || reply.ok !== true) {
        if (callback) callback(null)
        return
      }
      var result = reply.result && typeof reply.result === "object" ? reply.result : ({})
      root.inboxPending = Math.max(0, parseInt(result.pending, 10) || 0)
      root.generationQueued = Math.max(0, parseInt(result.queued, 10) || 0)
      root.generationRunning = Math.max(0, parseInt(result.running, 10) || 0)
      root.generationActive = result.generating === true
        || root.generationRunning > 0 || root.generationQueued > 0
      root.generatorError = String(result.error || "")
      if (callback) callback(Array.isArray(result.items) ? result.items : [])
    })
  }

  function approveCard(cardId, callback) {
    if (!root.connected) {
      if (callback) callback(false)
      return
    }
    root.request("inbox.approve", { card_id: String(cardId) }, function(reply) {
      var ok = !!reply && reply.ok === true
        && reply.result && reply.result.approved === true
      if (ok) root.inboxPending = Math.max(0, root.inboxPending - 1)
      if (callback) callback(ok)
    })
  }

  function dismissCard(cardId, callback) {
    if (!root.connected) {
      if (callback) callback(false)
      return
    }
    root.request("card.dismiss", { card_id: String(cardId) }, function(reply) {
      var ok = !!reply && reply.ok === true
        && reply.result && reply.result.dismissed === true
      if (ok) root.inboxPending = Math.max(0, root.inboxPending - 1)
      if (callback) callback(ok)
    })
  }

  function loadSettings(callback) {
    if (!root.connected) {
      if (callback) callback(null)
      return
    }
    root.request("settings.get", {}, function(reply) {
      if (!reply || reply.ok !== true) {
        if (callback) callback(null)
        return
      }
      if (callback) callback(reply.result && typeof reply.result === "object" ? reply.result : ({}))
    })
  }

  function saveSettings(payload, callback) {
    if (!root.connected) {
      if (callback) callback(null)
      return
    }
    root.request("settings.set", payload, function(reply) {
      if (!reply || reply.ok !== true) {
        if (callback) callback(null)
        return
      }
      var view = reply.result && typeof reply.result === "object" ? reply.result : ({})
      root.generatorReady = view.has_key === true
      if (callback) callback(view)
    })
  }

  function refreshNews() {
    if (!root.connected) return
    root.newsError = ""
    root.request("feed.refresh", {}, function(reply) {
      if (!reply || reply.ok !== true) {
        root.newsRefreshing = false
        root.newsError = root.replyError(reply, "could not refresh news")
        return
      }
      root.applyRefreshResult(reply.result && typeof reply.result === "object" ? reply.result : ({}))
    })
  }

  function applyRefreshResult(result) {
    if (result && result.accepted === true) {
      root.newsRefreshing = true
      newsRetryTimer.restart()
    } else {
      root.newsRefreshing = false
      root.loadNews(false)
    }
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
    root.newsLoading = false
    root.newsRefreshing = false
    root.newsEmptyRetries = 0
    newsRetryTimer.stop()
    newsEmptyTimer.stop()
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

  // A refresh is accepted asynchronously; give the fetches a few seconds,
  // then pull the list again. On disconnect the stop in onTransportDown wins.
  Timer {
    id: newsRetryTimer
    interval: 4000
    repeat: false
    onTriggered: {
      root.newsRefreshing = false
      root.loadNews(false)
    }
  }

  // No server push: poll the snapshot while the link is up. It deliberately
  // does not reload the news list, so a poll cannot move the reading cursor.
  Timer {
    id: newsPollTimer
    interval: 60000
    repeat: true
    running: root.connected
    onTriggered: root.refresh()
  }

  // The desktop dashboard reads `news`, so keep it fresh while it is visible.
  // It never marks seen; opening the panel is still the only thing that does.
  Timer {
    id: desktopNewsTimer
    interval: 5 * 60 * 1000
    repeat: true
    running: root.connected && root.desktopEnabled
    onTriggered: root.loadNews(false)
  }

  // Re-check while the shell runs, so a session that crosses midnight still
  // gets the reminder. The core still allows only one claim per local day.
  Timer {
    id: reminderTimer
    interval: 15 * 60 * 1000
    repeat: true
    running: root.connected && root.notifyDaily
    onTriggered: root.claimReminder()
  }

  Timer {
    id: newsEmptyTimer
    interval: 5000
    repeat: false
    onTriggered: root.loadNews(false)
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

  // The desktop dashboard lives here, not in a panel entry point: a `panel`
  // kind would make the shell route summon/hide to this item and stop reaching
  // the bar widget's popup. One service instance also means one surface no
  // matter how many bar widgets exist.
  Loader {
    id: desktopLoader
    // Nothing exists while the setting is off; the bar widget flips this.
    active: root.desktopEnabled
    source: Qt.resolvedUrl("Desktop.qml")
    onLoaded: {
      if (!item) return
      if ("shell" in item) item.shell = root.shell
      if ("manifest" in item) item.manifest = root.manifest
      if ("service" in item) item.service = root
    }
  }

  Component.onCompleted: root.attempt()
}
