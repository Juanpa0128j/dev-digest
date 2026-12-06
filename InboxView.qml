import QtQuick
import qs.Commons
import qs.Commons as Commons

// Review queue for generated cards. One card at a time: the answer is shown so
// the decision is informed, then `a` approves it into the schedule or `x`
// discards it. Generated text is untrusted, so every Text is PlainText.
Column {
  id: root

  property var service: null
  property color foreground: Commons.Color.foreground
  property string fontFamily: Style.font.family

  property var items: []
  property int selected: 0
  property var reveal: null
  property string status: ""
  property bool waiting: false
  property int ticks: 0

  readonly property var current: root.items.length > 0
    && root.selected >= 0 && root.selected < root.items.length
    ? root.items[root.selected] : null
  readonly property var question: root.current && root.current.question ? root.current.question : ({})
  readonly property var options: question.options && Array.isArray(question.options) ? question.options : []
  readonly property string track: root.current && root.current.track
    ? String(root.current.track).toUpperCase() : ""
  readonly property string concept: root.current && root.current.concept
    ? String(root.current.concept) : ""
  readonly property string bodyText: root.current && root.current.body
    ? String(root.current.body) : ""
  readonly property string prompt: question.prompt ? String(question.prompt) : ""
  readonly property string explanation: root.reveal && root.reveal.explain !== undefined
    ? String(root.reveal.explain) : ""

  readonly property color dim: Qt.darker(root.foreground, 1.5)
  readonly property color faint: Qt.darker(root.foreground, 1.9)
  readonly property color selectedFill: Style.selectedFillFor(root.foreground, Commons.Color.accent)

  spacing: Style.space(10)

  function load() {
    if (!root.service || !root.service.connected) return
    root.service.loadInbox(function(cards) {
      if (cards === null) {
        root.status = root.service.lastError || "could not load the inbox"
        return
      }
      root.items = cards
      if (root.selected >= cards.length) root.selected = Math.max(0, cards.length - 1)
      root.reveal = null
      if (root.service.generationActive) {
        root.waiting = true
        root.status = root.service.generationQueued > 0
          ? "generating… (" + root.service.generationQueued + " queued)"
          : "generating…"
      } else {
        root.waiting = false
        root.status = root.service.generatorError !== "" ? root.service.generatorError : ""
      }
      root.revealSelected()
    })
  }

  function revealSelected() {
    root.reveal = null
    if (!root.current || !root.service) return
    var id = root.current.id
    root.service.request("lesson.reveal", { card_id: id }, function(reply) {
      if (!root.current || root.current.id !== id) return
      if (!reply || reply.ok !== true) {
        root.status = root.service ? (root.service.lastError || "could not reveal the answer") : ""
        return
      }
      var result = reply.result && typeof reply.result === "object" ? reply.result : ({})
      root.reveal = { answer: result.answer, explain: String(result.explain || "") }
    })
  }

  function move(step) {
    if (root.items.length === 0) return
    root.selected = Math.max(0, Math.min(root.items.length - 1, root.selected + step))
    root.revealSelected()
  }

  function approve() {
    if (!root.current || !root.service) return
    var card = root.current
    root.service.approveCard(card.id, function(ok) {
      if (!ok) {
        root.status = root.service ? (root.service.lastError || "could not approve") : ""
        return
      }
      root.remove(card.id)
    })
  }

  function discard() {
    if (!root.current || !root.service) return
    var card = root.current
    root.service.dismissCard(card.id, function(ok) {
      if (!ok) {
        root.status = root.service ? (root.service.lastError || "could not discard") : ""
        return
      }
      root.remove(card.id)
    })
  }

  function remove(id) {
    var kept = []
    for (var i = 0; i < root.items.length; i += 1)
      if (root.items[i].id !== id) kept.push(root.items[i])
    root.items = kept
    if (root.selected >= kept.length) root.selected = Math.max(0, kept.length - 1)
    root.reveal = null
    root.revealSelected()
  }

  function generate() {
    if (!root.service) return
    if (!root.service.generatorReady) {
      root.status = "no generator key configured"
      return
    }
    root.status = "generating…"
    root.waiting = true
    root.ticks = 0
    root.service.generate(function(reply) {
      if (!reply || reply.ok !== true) {
        root.waiting = false
        root.status = root.service
          ? (root.service.generatorError || "could not start generation") : ""
      }
    })
  }

  function cancelQueued() {
    if (!root.service) return
    root.service.cancelGeneration(function(cancelled) {
      if (cancelled > 0) {
        root.status = cancelled === 1
          ? "cancelled 1 queued job"
          : "cancelled " + cancelled + " queued jobs"
      } else if (root.service && root.service.generationRunning > 0) {
        root.status = "no queued jobs; the active batch will finish"
      } else {
        root.status = "no queued jobs"
      }
    })
  }

  Timer {
    interval: 3000
    repeat: true
    running: root.waiting || (root.service && root.service.generationActive)
    onTriggered: {
      if (!root.service) return
      root.ticks += 1
      root.service.refresh()
      if (root.service.generationActive) {
        root.status = root.service.generationQueued > 0
          ? "generating… (" + root.service.generationQueued + " queued)"
          : "generating…"
        if (root.ticks >= 20) root.status = "still generating in the background…"
        return
      }
      root.waiting = false
      if (root.service.generatorError !== "") {
        root.status = root.service.generatorError
      } else if (root.items.length < root.service.inboxPending) {
        root.load()
      } else if (root.items.length === 0 && root.ticks > 2) {
        root.status = "nothing generated"
      } else {
        root.status = ""
      }
    }
  }

  // The panel can open before the service has finished its handshake; load as
  // soon as it connects instead of showing an empty inbox.
  onServiceChanged: {
    if (root.visible && root.service && root.service.connected) root.load()
  }

  Connections {
    target: root.service
    ignoreUnknownSignals: true
    function onConnectedChanged() {
      if (root.visible && root.service && root.service.connected && root.items.length === 0)
        root.load()
    }
    function onGeneratorErrorChanged() {
      if (root.service && root.service.generatorError !== "")
        root.status = root.service.generatorError
    }
  }

  Text {
    visible: root.status !== ""
    width: parent.width
    textFormat: Text.PlainText
    text: root.status
    color: root.service && (root.service.generationActive
      || root.status.indexOf("cancelled") === 0
      || root.status.indexOf("no queued jobs") === 0)
      ? Commons.Color.accent : Commons.Color.urgent
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
    wrapMode: Text.WordWrap
  }

  Text {
    visible: !root.current && root.status === ""
    width: parent.width
    textFormat: Text.PlainText
    text: "Inbox empty."
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.body
  }

  Text {
    visible: !root.current
    width: parent.width
    textFormat: Text.PlainText
    text: "g generate · c cancel queued · esc close"
    color: root.faint
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
  }

  Column {
    visible: !!root.current
    width: parent.width
    spacing: Style.space(10)

    Text {
      visible: root.track !== ""
      width: parent.width
      textFormat: Text.PlainText
      text: root.track
      color: Commons.Color.accent
      font.family: root.fontFamily
      font.pixelSize: Style.font.caption
      font.letterSpacing: 1
    }

    Text {
      visible: root.concept !== ""
      width: parent.width
      textFormat: Text.PlainText
      text: root.concept
      color: root.foreground
      font.family: root.fontFamily
      font.pixelSize: Style.font.heading
      font.bold: true
      wrapMode: Text.WordWrap
    }

    Text {
      visible: root.bodyText !== ""
      width: parent.width
      textFormat: Text.PlainText
      text: root.bodyText
      color: root.foreground
      font.family: root.fontFamily
      font.pixelSize: Style.font.body
      lineHeight: 1.35
      wrapMode: Text.WordWrap
    }

    Text {
      width: parent.width
      textFormat: Text.PlainText
      text: root.prompt
      color: root.foreground
      font.family: root.fontFamily
      font.pixelSize: Style.font.subtitle
      wrapMode: Text.WordWrap
    }

    Repeater {
      model: root.options

      delegate: Rectangle {
        required property int index
        required property var modelData

        readonly property bool correct: root.reveal !== null
          && Number(root.reveal.answer) === index

        width: parent.width
        height: optionText.implicitHeight + Style.space(12)
        radius: Style.cornerRadius
        color: correct ? root.selectedFill : "transparent"
        border.width: correct ? Style.spacing.hairline : 0
        border.color: Commons.Color.accent

        Text {
          id: optionText
          x: Style.space(10)
          y: Style.space(6)
          width: parent.width - Style.space(20)
          textFormat: Text.PlainText
          text: String(index + 1) + ". " + String(modelData)
          color: correct ? Commons.Color.accent : root.foreground
          font.family: root.fontFamily
          font.pixelSize: Style.font.body
          wrapMode: Text.WordWrap
        }
      }
    }

    Column {
      visible: root.explanation !== ""
      width: parent.width
      spacing: Style.space(4)

      Text {
        textFormat: Text.PlainText
        text: "WHY"
        color: root.dim
        font.family: root.fontFamily
        font.pixelSize: Style.font.caption
        font.letterSpacing: 1
      }

      Text {
        width: parent.width
        textFormat: Text.PlainText
        text: root.explanation
        color: root.foreground
        font.family: root.fontFamily
        font.pixelSize: Style.font.body
        lineHeight: 1.35
        wrapMode: Text.WordWrap
      }
    }

    Text {
      width: parent.width
      textFormat: Text.PlainText
      text: String(root.selected + 1) + " / " + String(root.items.length)
        + " · a approve · x discard · j/k next · g generate · c cancel queued"
      color: root.faint
      font.family: root.fontFamily
      font.pixelSize: Style.font.caption
      wrapMode: Text.WordWrap
    }
  }
}
