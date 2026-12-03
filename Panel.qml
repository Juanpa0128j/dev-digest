import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// The digest popup. BarWidget.qml owns the glyph and hands this the button it
// hangs from, the widget the bar identifies the panel by, and the service.
// The reader state machine lives here; LessonView.qml draws each phase.
Panel {
  id: root
  moduleName: "jp.devdigest"
  ipcTarget: "jp.devdigest"
  manageIpc: false

  property var anchorItem: null

  // The bar tracks the widget mounted in its slot — BarWidget.qml — not this
  // nested panel, so everything the bar identifies a panel by uses that.
  property var hostWidget: null
  readonly property var barIdentity: hostWidget || root

  // Single source of truth, owned by the service plugin.
  property var service: null

  // Guarded so the panel renders before the bar is injected.
  readonly property color contentForeground: bar ? bar.foreground : Commons.Color.foreground
  readonly property string contentFontFamily: bar ? bar.fontFamily : Style.font.family

  // Phases: loading, reading, revealed, graded, empty, offline.
  property string phase: "loading"
  property var card: null
  property int picked: -1
  property var reveal: null
  property var gradeResult: null
  property real startedMs: 0
  // Set only when the link drops with a card still on screen, so the card is
  // kept and a small line explains why grading no longer works.
  property string offlineNote: ""
  property string errorText: ""
  // A request is out; its callback is the only thing that clears this, except
  // a disconnect, which drops the listeners in Service.qml.
  property bool awaitingReply: false

  readonly property string errorDetail: root.errorText !== ""
    ? root.errorText
    : root.service ? String(root.service.lastError || "") : ""

  function open() {
    root.controller.show()
    // An answer in progress survives reopening; anything else starts over.
    if (root.awaitingReply || root.phase === "reading" || root.phase === "revealed") return
    root.reload()
  }

  function close() {
    root.controller.hide()
  }

  function toggle() {
    if (root.opened) root.close()
    else root.open()
  }

  function reload() {
    if (root.awaitingReply) return
    root.phase = "loading"
    root.card = null
    root.picked = -1
    root.reveal = null
    root.gradeResult = null
    root.startedMs = 0
    root.offlineNote = ""
    root.errorText = ""

    if (!root.service || !root.service.connected) {
      root.phase = "offline"
      return
    }

    root.awaitingReply = true
    root.service.request("lesson.next", { new_per_day: root.service.newPerDay }, function(reply) {
      root.awaitingReply = false
      if (!reply) {
        root.phase = "offline"
        return
      }
      if (reply.ok === true) {
        const result = reply.result || ({})
        const next = result.card || ({})
        if (!next.id) {
          root.phase = "offline"
          root.errorText = "The core sent no card."
          return
        }
        root.card = next
        root.picked = -1
        root.reveal = null
        root.gradeResult = null
        root.startedMs = Date.now()
        root.phase = "reading"
        return
      }
      var error = reply.error || ({})
      if (String(error.code || "") === "no_lessons") {
        root.phase = "empty"
        return
      }
      root.phase = "offline"
      root.errorText = String(error.message || error.code || "request failed")
    })
  }

  function replyError(reply, fallback) {
    var error = reply && reply.error ? reply.error : null
    var text = error ? String(error.message || error.code || "") : ""
    return text !== "" ? text : fallback
  }

  function check() {
    if (root.phase !== "reading" || root.picked < 0 || !root.card) return
    if (!root.service || !root.service.connected) {
      root.offlineNote = "core offline — reconnecting"
      return
    }
    root.awaitingReply = true
    root.service.request("lesson.reveal", { card_id: root.card.id }, function(reply) {
      root.awaitingReply = false
      if (!reply || reply.ok !== true) {
        root.offlineNote = root.replyError(reply, "could not check the answer")
        return
      }
      var result = reply.result || ({})
      root.reveal = { answer: result.answer, explain: String(result.explain || "") }
      root.offlineNote = ""
      root.phase = "revealed"
    })
  }

  function grade(value) {
    if (root.phase !== "revealed" || !root.card) return
    if (!root.service || !root.service.connected) {
      root.offlineNote = "core offline — reconnecting"
      return
    }
    root.awaitingReply = true
    var elapsed = Math.max(0, Date.now() - root.startedMs)
    root.service.request("lesson.grade",
      { card_id: root.card.id, grade: value, elapsed_ms: elapsed },
      function(reply) {
        root.awaitingReply = false
        if (!reply || reply.ok !== true) {
          root.offlineNote = root.replyError(reply, "could not record the grade")
          return
        }
        root.gradeResult = reply.result || ({})
        root.offlineNote = ""
        root.phase = "graded"
        if (root.service) root.service.refresh()
      })
  }

  function pick(index) {
    if (root.phase !== "reading") return
    if (index < 0 || index > 3) return
    root.picked = index
  }

  function movePick(dx, dy) {
    if (root.phase !== "reading") return
    if (root.picked < 0) {
      root.picked = 0
      return
    }
    var step = dy !== 0 ? dy : (dx !== 0 ? dx : 0)
    root.picked = Math.max(0, Math.min(3, root.picked + step))
  }

  onServiceChanged: {
    if (root.opened && root.service && root.service.connected && root.phase === "offline")
      root.reload()
  }

  Connections {
    target: root.service
    ignoreUnknownSignals: true

    function onConnectedChanged() {
      if (!root.service) return
      if (root.service.connected) {
        root.offlineNote = ""
        if (root.opened && root.phase === "offline") root.reload()
        return
      }
      // Service.qml drops its listeners on a disconnect; any in-flight callback
      // is gone for good, so the reader must not wait on it.
      root.awaitingReply = false
      if (root.phase === "loading") {
        root.phase = "offline"
        root.errorText = String(root.service.lastError || "")
      } else if (root.card && (root.phase === "reading" || root.phase === "revealed" || root.phase === "graded")) {
        root.offlineNote = "core offline — reconnecting"
      }
    }
  }

  KeyboardPanel {
    id: panel
    anchorItem: root.anchorItem
    owner: root.barIdentity
    bar: root.bar
    open: root.opened
    // Anchor under the widget rather than the middle of the bar.
    centerOnBar: false
    focusTarget: panel.loadedContent
    contentWidth: panel.fittedContentWidth(Style.space(460))
    contentHeight: panel.fittedContentHeight(panel.loadedContentHeight)

    content: PanelKeyCatcher {
      id: keyCatcher
      implicitHeight: view.implicitHeight
      anchors.fill: parent
      onMoveRequested: function(dx, dy) { root.movePick(dx, dy) }
      onActivateRequested: {
        if (root.phase === "reading" && root.picked >= 0) root.check()
        else if (root.phase === "graded" || root.phase === "empty" || root.phase === "offline") root.reload()
      }
      onCloseRequested: root.close()
      onTextKey: function(t) {
        if (t === "r" || t === "R") {
          root.reload()
          return
        }
        if (t.length === 1 && t >= "1" && t <= "4") {
          const n = parseInt(t, 10)
          if (root.phase === "reading") root.pick(n - 1)
          else if (root.phase === "revealed") root.grade(n)
        }
      }

      Flickable {
        id: scroll
        anchors.fill: parent
        contentWidth: width
        contentHeight: view.implicitHeight
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        interactive: contentHeight > height

        LessonView {
          id: view
          width: scroll.width
          phase: root.phase
          card: root.card
          picked: root.picked
          reveal: root.reveal
          gradeResult: root.gradeResult
          offlineNote: root.offlineNote
          errorText: root.errorDetail
          foreground: root.contentForeground
          fontFamily: root.contentFontFamily
          onOptionPicked: function(index) { root.pick(index) }
          onGradeChosen: function(value) { root.grade(value) }
          onRetryRequested: root.reload()
        }
      }
    }
  }
}
