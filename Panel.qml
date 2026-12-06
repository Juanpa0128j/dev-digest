import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// The digest popup. BarWidget.qml owns the glyph and hands this the button it
// hangs from, the widget the bar identifies the panel by, and the service.
// The reader state machine lives here; LessonView.qml draws each phase.
Panel {
  id: root
  moduleName: "io.github.juanpa0128j.dev-digest"
  ipcTarget: "io.github.juanpa0128j.dev-digest"
  manageIpc: false

  property var anchorItem: null

  // The bar tracks the widget mounted in its slot — BarWidget.qml — not this
  // nested panel, so everything the bar identifies a panel by uses that.
  property var hostWidget: null
  readonly property var barIdentity: hostWidget || root

  // Single source of truth, owned by the service plugin.
  property var service: null

  // Two views in one card; Tab (or a click) swaps them.
  property string tab: "lessons"
  readonly property int unreadCount: root.service ? Math.max(0, root.service.unread || 0) : 0
  readonly property int pendingCount: root.service ? Math.max(0, root.service.inboxPending || 0) : 0
  // The two views live in the KeyboardPanel component below, whose ids are not
  // visible from here; the content root reports its active view height instead.
  readonly property real activeViewHeight: panel.loadedContent
    ? panel.loadedContent.viewHeight || 0 : 0

  // Guarded so the panel renders before the bar is injected.
  readonly property color contentForeground: bar ? bar.foreground : Commons.Color.foreground
  readonly property string contentFontFamily: bar ? bar.fontFamily : Style.font.family

  // Phases: loading, reading, revealed, graded, empty, offline.
  property string phase: "loading"
  property var card: null
  property var lessonQueue: []
  property int lessonIndex: 0
  readonly property string queuePosition: root.lessonQueue.length > 0
    ? (root.lessonIndex + 1) + " / " + root.lessonQueue.length : ""
  readonly property bool isRecall: card && card.question
    ? String(card.question.type || "") === "recall" : false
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
    // Clear-on-open: the core marks every unseen item and returns the count
    // from before marking, which Service turns into a 0 badge.
    if (root.service) root.service.loadNews(true)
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

  function setTab(name) {
    if (name !== "lessons" && name !== "news" && name !== "inbox" && name !== "settings") return
    if (root.tab === name) return
    root.tab = name
    // Opening the news tab with nothing cached pulls the list without
    // touching the seen state.
    if (name === "news" && root.service
        && (!root.service.news || root.service.news.length === 0))
      root.service.loadNews(false)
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
    root.lessonQueue = []
    root.lessonIndex = 0

    if (!root.service || !root.service.connected) {
      root.phase = "offline"
      return
    }

    root.awaitingReply = true
    root.service.loadQueue(function(queue) {
      root.awaitingReply = false
      if (!queue) {
        root.phase = "offline"
        root.errorText = root.service ? String(root.service.lastError || "") : ""
        return
      }
      var cards = Array.isArray(queue.cards) ? queue.cards : []
      root.lessonQueue = cards
      root.lessonIndex = 0
      if (cards.length === 0) {
        root.phase = "empty"
        return
      }
      root.showCard(cards[0])
    })
  }

  function showCard(card) {
    root.card = card
    root.picked = -1
    root.reveal = null
    root.gradeResult = null
    root.startedMs = Date.now()
    root.offlineNote = ""
    root.errorText = ""
    root.phase = "reading"
  }

  function removeCurrentCard() {
    var queue = root.lessonQueue.slice()
    if (root.lessonIndex >= 0 && root.lessonIndex < queue.length)
      queue.splice(root.lessonIndex, 1)
    root.lessonQueue = queue
    if (root.lessonIndex >= queue.length)
      root.lessonIndex = Math.max(0, queue.length - 1)
  }

  // Drop the graded card, then show the next one (or the previous on k).
  function advanceAfterGrade(step) {
    var index = root.lessonIndex
    root.removeCurrentCard()
    if (root.lessonQueue.length === 0) {
      root.reload()
      return
    }
    var next = index
    if (step < 0) next = index - 1
    if (next < 0) next = root.lessonQueue.length - 1
    if (next >= root.lessonQueue.length) next = 0
    root.lessonIndex = next
    root.showCard(root.lessonQueue[next])
  }

  function selectLesson(step) {
    if (root.lessonQueue.length === 0) return
    if (root.phase === "graded") {
      root.advanceAfterGrade(step > 0 ? 0 : -1)
      return
    }
    var next = root.lessonIndex + step
    if (next < 0) next = root.lessonQueue.length - 1
    if (next >= root.lessonQueue.length) next = 0
    root.lessonIndex = next
    root.showCard(root.lessonQueue[next])
  }

  function replyError(reply, fallback) {
    var error = reply && reply.error ? reply.error : null
    var text = error ? String(error.message || error.code || "") : ""
    return text !== "" ? text : fallback
  }

  function check() {
    if (root.phase !== "reading" || !root.card) return
    if (root.picked < 0 && !root.isRecall) return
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
    if (root.phase !== "reading" || root.isRecall) return
    if (index < 0 || index > 3) return
    root.picked = index
  }

  function movePick(dx, dy) {
    if (root.phase !== "reading" || root.isRecall) return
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
      implicitHeight: contentColumn.implicitHeight
      // Read by the panel root, which cannot see this component's ids.
      property real viewHeight: root.tab === "news"
        ? newsView.implicitHeight
        : root.tab === "inbox" ? inboxView.implicitHeight
        : root.tab === "settings" ? settingsView.implicitHeight
        : lessonView.implicitHeight
      blocked: root.tab === "settings" && settingsView.editing
      anchors.fill: parent
      onMoveRequested: function(dx, dy) {
        if (root.tab === "news") newsView.moveSelection(dy !== 0 ? dy : dx)
        else if (root.tab === "inbox") inboxView.move(dy !== 0 ? dy : dx)
        else if (root.tab === "lessons") {
          if (dy !== 0) {
            root.selectLesson(dy)
            scroll.contentY = 0
          } else {
            root.movePick(dx, dy)
          }
        }
      }
      onActivateRequested: {
        if (root.tab === "news") {
          newsView.activate()
          return
        }
        if (root.tab === "inbox") {
          inboxView.approve()
          return
        }
        if (root.tab === "settings") {
          settingsView.save()
          return
        }
        if (root.phase === "reading" && (root.picked >= 0 || root.isRecall)) root.check()
        else if (root.phase === "graded") root.advanceAfterGrade(0)
        else if (root.phase === "empty" || root.phase === "offline") root.reload()
      }
      onCloseRequested: root.close()
      onDeleteRequested: {
        if (root.tab === "inbox") inboxView.discard()
      }
      onTabRequested: function(direction) {
        var order = ["lessons", "news", "inbox", "settings"]
        var index = order.indexOf(root.tab)
        var step = direction < 0 ? -1 : 1
        var next = order[(index + step + order.length) % order.length]
        root.setTab(next)
        if (next === "inbox") inboxView.load()
        else if (next === "settings") settingsView.load()
      }
      onTextKey: function(t) {
        if (root.tab === "settings") {
          if (t === "r" || t === "R") settingsView.load()
          else if (t === "s" || t === "S") settingsView.save()
          return
        }
        if (root.tab === "inbox") {
          if (t === "a" || t === "A") inboxView.approve()
          else if (t === "g" || t === "G") inboxView.generate()
          else if (t === "c" || t === "C") inboxView.cancelQueued()
          else if (t === "r" || t === "R") inboxView.load()
          return
        }
        if (root.tab === "news") {
          // 1-4 are lesson shortcuts and intentionally do nothing here.
          if (t === "r" || t === "R") {
            if (root.service) root.service.refreshNews()
          }
          return
        }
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

      Connections {
        target: root
        function onOpenedChanged() {
          if (!root.opened) return
          if (root.tab === "inbox") inboxView.load()
          else if (root.tab === "settings") settingsView.load()
        }
        function onTabChanged() { scroll.contentY = 0 }
      }

      Column {
        id: contentColumn
        width: parent.width
        spacing: Style.space(8)

        Row {
          id: tabHeader
          width: parent.width
          spacing: Style.space(16)

          Item {
            width: lessonsLabel.implicitWidth
            height: lessonsLabel.implicitHeight

            Text {
              id: lessonsLabel
              textFormat: Text.PlainText
              text: "LESSONS"
              color: root.tab === "lessons" ? Commons.Color.accent : Qt.darker(root.contentForeground, 1.5)
              font.family: root.contentFontFamily
              font.pixelSize: Style.font.caption
              font.letterSpacing: 1
            }

            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: root.setTab("lessons")
            }
          }

          Item {
            width: newsLabels.implicitWidth
            height: newsLabels.implicitHeight

            Row {
              id: newsLabels
              spacing: Style.space(4)

              Text {
                textFormat: Text.PlainText
                text: "NEWS"
                color: root.tab === "news" ? Commons.Color.accent : Qt.darker(root.contentForeground, 1.5)
                font.family: root.contentFontFamily
                font.pixelSize: Style.font.caption
                font.letterSpacing: 1
              }

              Text {
                visible: root.unreadCount > 0
                textFormat: Text.PlainText
                text: String(root.unreadCount)
                color: Commons.Color.accent
                font.family: root.contentFontFamily
                font.pixelSize: Style.font.caption
              }
            }

            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: root.setTab("news")
            }
          }

          Item {
            width: inboxLabels.implicitWidth
            height: inboxLabels.implicitHeight

            Row {
              id: inboxLabels
              spacing: Style.space(4)

              Text {
                textFormat: Text.PlainText
                text: "INBOX"
                color: root.tab === "inbox" ? Commons.Color.accent : Qt.darker(root.contentForeground, 1.5)
                font.family: root.contentFontFamily
                font.pixelSize: Style.font.caption
                font.letterSpacing: 1
              }

              Text {
                visible: root.pendingCount > 0
                textFormat: Text.PlainText
                text: String(root.pendingCount)
                color: Commons.Color.accent
                font.family: root.contentFontFamily
                font.pixelSize: Style.font.caption
              }
            }

            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: {
                root.setTab("inbox")
                inboxView.load()
              }
            }
          }

          Item {
            width: settingsLabel.implicitWidth
            height: settingsLabel.implicitHeight

            Text {
              id: settingsLabel
              textFormat: Text.PlainText
              text: "SETTINGS"
              color: root.tab === "settings" ? Commons.Color.accent : Qt.darker(root.contentForeground, 1.5)
              font.family: root.contentFontFamily
              font.pixelSize: Style.font.caption
              font.letterSpacing: 1
            }

            MouseArea {
              anchors.fill: parent
              cursorShape: Qt.PointingHandCursor
              onClicked: {
                root.setTab("settings")
                settingsView.load()
              }
            }
          }
        }

        Flickable {
          id: scroll
          width: parent.width
          // The panel may be shorter than the lesson; cap the viewport so the
          // body scrolls instead of being clipped by the popup.
          height: Math.min(root.activeViewHeight, Style.space(520))
          contentWidth: width
          contentHeight: root.activeViewHeight
          clip: true
          boundsBehavior: Flickable.StopAtBounds
          interactive: contentHeight > height

          LessonView {
            id: lessonView
            visible: root.tab === "lessons"
            width: scroll.width
            phase: root.phase
            card: root.card
            queuePosition: root.queuePosition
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

          NewsView {
            id: newsView
            visible: root.tab === "news"
            width: scroll.width
            service: root.service
            foreground: root.contentForeground
            fontFamily: root.contentFontFamily
          }

          InboxView {
            id: inboxView
            visible: root.tab === "inbox"
            width: scroll.width
            service: root.service
            foreground: root.contentForeground
            fontFamily: root.contentFontFamily
          }

          SettingsView {
            id: settingsView
            visible: root.tab === "settings"
            width: scroll.width
            service: root.service
            foreground: root.contentForeground
            fontFamily: root.contentFontFamily
          }
        }
      }
    }
  }
}
