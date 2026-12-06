import QtQuick
import qs.Commons
import qs.Commons as Commons

// Renders one phase of the reader. All lesson text is plain, wrapped text:
// card bodies and questions are untrusted corpus input.
Column {
  id: root

  property string phase: "loading"
  property var card: null
  property string queuePosition: ""
  property int picked: -1
  property var reveal: null
  property var gradeResult: null
  property string offlineNote: ""
  property string errorText: ""
  property color foreground: Commons.Color.foreground
  property string fontFamily: Style.font.family

  signal optionPicked(int index)
  signal gradeChosen(int grade)
  signal retryRequested()

  spacing: Style.space(12)

  readonly property var question: card && card.question ? card.question : ({})
  readonly property var options: question.options && Array.isArray(question.options) ? question.options : []
  readonly property bool isRecall: String(question.type || "choice") === "recall"
  readonly property var snippet: card && card.snippet ? card.snippet : ({})
  readonly property bool hasCard: !!card && card.id !== undefined && card.id !== null && String(card.id) !== ""
  readonly property bool showCard: root.hasCard && (phase === "reading" || phase === "revealed" || phase === "graded")
  readonly property bool answered: phase === "revealed" || phase === "graded"
  readonly property string bodyText: card && card.body ? String(card.body) : ""
  readonly property string track: card && card.track ? String(card.track).toUpperCase() : ""
  readonly property string concept: card && card.concept ? String(card.concept) : ""
  readonly property string prompt: question.prompt ? String(question.prompt) : ""
  readonly property string snippetCode: snippet.code ? String(snippet.code) : ""
  readonly property string snippetLang: snippet.lang ? String(snippet.lang).toUpperCase() : ""
  readonly property string explanation: reveal && reveal.explain !== undefined ? String(reveal.explain) : ""

  readonly property color dim: Qt.darker(root.foreground, 1.5)
  readonly property color faint: Qt.darker(root.foreground, 1.9)
  readonly property color selectedFill: Style.selectedFillFor(root.foreground, Commons.Color.accent)
  readonly property color hoverFill: Style.hoverFillFor(root.foreground, Commons.Color.accent)

  readonly property string statusTitle: root.phase === "empty" ? "Nothing due right now." : "Core offline"
  readonly property string statusMessage: root.phase === "empty" ? "New cards reset at midnight." : root.errorText

  readonly property string hint: {
    if (root.phase === "reading")
      return root.isRecall
        ? "j/k lesson · enter reveal · esc close"
        : "j/k lesson · h/l option · 1-4 pick · enter check";
    if (root.phase === "revealed") return "j/k lesson · 1 again · 2 hard · 3 good · 4 easy"
    if (root.phase === "graded") return "j/k lesson · enter next · esc close"
    if (root.phase === "empty") return "r reload · esc close"
    if (root.phase === "offline") return "enter retry · esc close"
    return "esc close"
  }

  readonly property string dueText: {
    if (!root.gradeResult) return ""
    var days = Number(root.gradeResult.interval_days)
    if (!isFinite(days) || days < 1) return "Next due in 10 minutes"
    if (Math.round(days) === 1) return "Next due in 1 day"
    return "Next due in " + Math.round(days) + " days"
  }

  // Offline line kept above a card that was already on screen.
  Text {
    visible: root.offlineNote !== ""
    width: parent.width
    textFormat: Text.PlainText
    text: root.offlineNote
    color: Commons.Color.urgent
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
    wrapMode: Text.WordWrap
  }

  Text {
    visible: root.phase === "loading"
    textFormat: Text.PlainText
    text: "Loading…"
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.body
  }

  Column {
    visible: root.phase === "empty" || root.phase === "offline"
    width: parent.width
    spacing: Style.space(6)

    Text {
      width: parent.width
      textFormat: Text.PlainText
      text: root.statusTitle
      color: root.foreground
      font.family: root.fontFamily
      font.pixelSize: Style.font.subtitle
      font.bold: true
      wrapMode: Text.WordWrap
    }

    Text {
      visible: root.statusMessage !== ""
      width: parent.width
      textFormat: Text.PlainText
      text: root.statusMessage
      color: root.dim
      font.family: root.fontFamily
      font.pixelSize: Style.font.bodySmall
      wrapMode: Text.WordWrap
    }

    Text {
      visible: root.phase === "offline"
      width: parent.width
      textFormat: Text.PlainText
      text: "retrying…"
      color: root.faint
      font.family: root.fontFamily
      font.pixelSize: Style.font.caption
    }
  }

  Column {
    id: cardColumn
    visible: root.showCard
    width: parent.width
    spacing: Style.space(10)

    Text {
      visible: root.track !== ""
      width: parent.width
      textFormat: Text.PlainText
      text: root.track + (root.queuePosition !== "" ? "  ·  " + root.queuePosition : "")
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

    // Code wraps rather than scrolling sideways: a nested horizontal Flickable
    // would fight the vertical one for wheel and arrow input.
    Rectangle {
      visible: root.snippetCode !== ""
      width: parent.width
      height: snippetColumn.implicitHeight + Style.space(16)
      radius: Style.cornerRadius
      color: Style.selectedFill

      Column {
        id: snippetColumn
        x: Style.space(10)
        y: Style.space(8)
        width: parent.width - Style.space(20)
        spacing: Style.space(4)

        Text {
          visible: root.snippetLang !== ""
          textFormat: Text.PlainText
          text: root.snippetLang
          color: root.dim
          font.family: root.fontFamily
          font.pixelSize: Style.font.caption
          font.letterSpacing: 1
        }

        Text {
          width: parent.width
          textFormat: Text.PlainText
          text: root.snippetCode
          color: root.foreground
          font.family: Style.font.family
          font.pixelSize: Style.font.bodySmall
          wrapMode: Text.WrapAnywhere
        }
      }
    }

    Text {
      visible: root.prompt !== ""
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
        id: option
        required property int index
        required property var modelData

        readonly property bool isPicked: root.picked === option.index
        readonly property bool isCorrect: root.reveal !== null && Number(root.reveal.answer) === option.index
        readonly property bool isWrong: root.reveal !== null && option.isPicked && !option.isCorrect

        width: cardColumn.width
        height: optionRow.implicitHeight + Style.space(16)
        radius: Style.cornerRadius
        color: option.isCorrect ? root.selectedFill
          : option.isWrong ? Style.selectedFillFor(Commons.Color.urgent, Commons.Color.accent, Commons.Color.urgent)
          : root.phase === "reading" && option.isPicked ? root.selectedFill
          : optionMouse.containsMouse && root.phase === "reading" ? root.hoverFill
          : "transparent"
        border.width: option.isCorrect || option.isWrong ? Style.spacing.hairline : 0
        border.color: option.isCorrect ? Commons.Color.accent
          : option.isWrong ? Commons.Color.urgent
          : "transparent"

        Row {
          id: optionRow
          x: Style.space(10)
          y: Style.space(8)
          width: option.width - Style.space(20)
          spacing: Style.space(10)

          Rectangle {
            id: badge
            width: Style.space(20)
            height: width
            radius: width / 2
            color: option.isCorrect ? Style.selectedFillFor(Commons.Color.accent, Commons.Color.accent)
              : option.isWrong ? Style.selectedFillFor(Commons.Color.urgent, Commons.Color.accent, Commons.Color.urgent)
              : Style.normalFillFor(root.foreground, Commons.Color.accent)

            Text {
              anchors.centerIn: parent
              textFormat: Text.PlainText
              text: String(option.index + 1)
              color: option.isCorrect ? Commons.Color.accent
                : option.isWrong ? Commons.Color.urgent
                : root.dim
              font.family: root.fontFamily
              font.pixelSize: Style.font.caption
            }
          }

          Text {
            width: optionRow.width - badge.width - (optionGlyph.visible ? optionGlyph.width + optionRow.spacing * 2 : optionRow.spacing)
            textFormat: Text.PlainText
            text: String(option.modelData)
            color: option.isCorrect ? Commons.Color.accent
              : option.isWrong ? Commons.Color.urgent
              : root.foreground
            font.family: root.fontFamily
            font.pixelSize: Style.font.body
            wrapMode: Text.WordWrap
          }

          Text {
            id: optionGlyph
            visible: option.isCorrect || option.isWrong
            width: Style.space(16)
            textFormat: Text.PlainText
            text: option.isCorrect ? "󰄬" : "✕"
            color: option.isCorrect ? Commons.Color.accent : Commons.Color.urgent
            font.family: root.fontFamily
            font.pixelSize: Style.font.body
            horizontalAlignment: Text.AlignRight
          }
        }

        MouseArea {
          id: optionMouse
          anchors.fill: parent
          enabled: root.phase === "reading"
          hoverEnabled: true
          cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
          onClicked: root.optionPicked(option.index)
        }
      }
    }

    Column {
      visible: root.answered && root.explanation !== ""
      width: parent.width
      spacing: Style.space(4)

      Text {
        textFormat: Text.PlainText
        text: root.isRecall ? "ANSWER" : "WHY"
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

    Row {
      visible: root.phase === "revealed"
      width: parent.width
      spacing: Style.space(6)

      Repeater {
        model: ["Again", "Hard", "Good", "Easy"]

        delegate: Rectangle {
          required property string modelData
          required property int index

          width: (parent.width - Style.space(6) * 3) / 4
          height: Style.space(32)
          radius: Style.cornerRadius
          color: gradeMouse.containsMouse
            ? Style.pressedFillFor(root.foreground, Commons.Color.accent)
            : Style.normalFillFor(root.foreground, Commons.Color.accent)
          border.width: Style.spacing.hairline
          border.color: Style.normalBorderFor(root.foreground, Commons.Color.accent)

          Text {
            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: String(index + 1) + " " + modelData
            color: root.foreground
            font.family: root.fontFamily
            font.pixelSize: Style.font.bodySmall
          }

          MouseArea {
            id: gradeMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: root.gradeChosen(index + 1)
          }
        }
      }
    }

    Text {
      visible: root.phase === "graded" && root.gradeResult !== null
      width: parent.width
      textFormat: Text.PlainText
      text: root.dueText
      color: root.dim
      font.family: root.fontFamily
      font.pixelSize: Style.font.body
      wrapMode: Text.WordWrap
    }
  }

  Rectangle {
    width: parent.width
    height: Style.spacing.hairline
    color: root.foreground
    opacity: 0.1
  }

  Text {
    width: parent.width
    textFormat: Text.PlainText
    text: root.hint
    color: root.faint
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
    wrapMode: Text.WordWrap
  }
}
