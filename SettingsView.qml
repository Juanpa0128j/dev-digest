import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// Settings form for the generator. The key is write-only: it is sent on save
// and never returned, so the field always starts blank with a "saved" hint.
Column {
  id: root

  property var service: null
  property color foreground: Commons.Color.foreground
  property string fontFamily: Style.font.family

  property string provider: "openai_compatible"
  property bool hasKey: false
  property bool saving: false
  property bool loaded: false
  property string status: ""

  readonly property bool openCode: root.provider === "opencode"
  readonly property bool editing: baseField.activeFocus || modelField.activeFocus
    || keyField.activeFocus || topicsField.activeFocus || perBatchField.activeFocus
  readonly property color dim: Qt.darker(root.foreground, 1.5)
  readonly property color faint: Qt.darker(root.foreground, 1.9)

  spacing: Style.space(8)

  function load() {
    if (!root.service || !root.service.connected) return
    root.service.loadSettings(function(view) {
      if (!view) {
        root.status = root.service.lastError || "could not load settings"
        return
      }
      root.provider = String(view.provider || "openai_compatible")
      root.hasKey = view.has_key === true
      baseField.text = String(view.base_url || "")
      modelField.text = String(view.model || "")
      keyField.text = ""
      topicsField.text = (view.topics || []).join(", ")
      perBatchField.text = String(view.per_batch || view.per_day || 6)
      root.status = ""
      root.loaded = true
    })
  }

  function save() {
    if (!root.service || !root.service.connected) return
    var list = []
    var parts = topicsField.text.split(",")
    for (var i = 0; i < parts.length; i += 1) {
      var value = parts[i].trim().toLowerCase()
      if (value !== "") list.push(value)
    }
    var payload = {
      provider: root.provider,
      model: modelField.text.trim(),
      topics: list,
      per_batch: Math.max(1, Math.min(30, parseInt(perBatchField.text, 10) || 6))
    }
    if (root.provider === "openai_compatible") payload.base_url = baseField.text.trim()
    if (keyField.text.trim() !== "") payload.api_key = keyField.text.trim()

    root.saving = true
    root.service.saveSettings(payload, function(view) {
      root.saving = false
      if (!view) {
        root.status = root.service.lastError || "could not save"
        return
      }
      root.hasKey = view.has_key === true
      root.provider = String(view.provider || root.provider)
      keyField.text = ""
      root.status = "saved"
    })
  }

  onServiceChanged: {
    if (root.visible && root.service && root.service.connected) root.load()
  }

  Connections {
    target: root.service
    ignoreUnknownSignals: true
    function onConnectedChanged() {
      if (root.visible && root.service && root.service.connected && !root.loaded)
        root.load()
    }
  }

  Text {
    width: parent.width
    textFormat: Text.PlainText
    text: "Generator"
    color: root.foreground
    font.family: root.fontFamily
    font.pixelSize: Style.font.subtitle
    font.bold: true
  }

  Text {
    width: parent.width
    textFormat: Text.PlainText
    text: "OpenCode calls the remote inference API with a personal API key. OpenAI-compatible works with any chat endpoint."
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.bodySmall
    wrapMode: Text.WordWrap
  }

  Row {
    spacing: Style.space(8)

    Button {
      text: "OpenCode"
      selected: root.provider === "opencode"
      bordered: true
      foreground: root.foreground
      accent: Commons.Color.accent
      onClicked: root.provider = "opencode"
    }

    Button {
      text: "OpenAI-compatible"
      selected: root.provider === "openai_compatible"
      bordered: true
      foreground: root.foreground
      accent: Commons.Color.accent
      onClicked: root.provider = "openai_compatible"
    }
  }

  Text {
    visible: root.openCode
    width: parent.width
    textFormat: Text.PlainText
    text: "Endpoint: https://opencode.ai/inference/go/openai/v1"
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
    wrapMode: Text.WordWrap
  }

  Text {
    visible: !root.openCode
    width: parent.width
    textFormat: Text.PlainText
    text: "Base URL"
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
  }

  TextField {
    id: baseField
    visible: !root.openCode
    width: parent.width
    foreground: root.foreground
    font.family: root.fontFamily
    placeholderText: "https://api.openai.com/v1"
    onAccepted: root.save()
    Keys.onEscapePressed: { focus = false; event.accepted = true }
  }

  Text {
    width: parent.width
    textFormat: Text.PlainText
    text: root.openCode ? "Model id" : "Model"
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
  }

  TextField {
    id: modelField
    width: parent.width
    foreground: root.foreground
    font.family: root.fontFamily
    placeholderText: root.openCode ? "deepseek-v4.1-flash" : "gpt-4.1-mini"
    onAccepted: root.save()
    Keys.onEscapePressed: { focus = false; event.accepted = true }
  }

  Text {
    width: parent.width
    textFormat: Text.PlainText
    text: "API key"
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
  }

  TextField {
    id: keyField
    width: parent.width
    password: true
    foreground: root.foreground
    font.family: root.fontFamily
    placeholderText: root.hasKey ? "saved — leave blank to keep" : "paste your key"
    onAccepted: root.save()
    Keys.onEscapePressed: { focus = false; event.accepted = true }
  }

  Text {
    width: parent.width
    textFormat: Text.PlainText
    text: "Topics (comma separated)"
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
  }

  TextField {
    id: topicsField
    width: parent.width
    foreground: root.foreground
    font.family: root.fontFamily
    placeholderText: "rust, c, cpp, agents, swe, architecture"
    onAccepted: root.save()
    Keys.onEscapePressed: { focus = false; event.accepted = true }
  }

  Text {
    width: parent.width
    textFormat: Text.PlainText
    text: "Cards per batch"
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
  }

  TextField {
    id: perBatchField
    width: Style.space(80)
    foreground: root.foreground
    font.family: root.fontFamily
    inputMethodHints: Qt.ImhDigitsOnly
    onAccepted: root.save()
    Keys.onEscapePressed: { focus = false; event.accepted = true }
  }

  Row {
    spacing: Style.space(10)

    Button {
      text: root.saving ? "Saving…" : "Save"
      bordered: true
      foreground: root.foreground
      accent: Commons.Color.accent
      onClicked: root.save()
    }

    Button {
      text: "Reload"
      bordered: true
      foreground: root.foreground
      accent: Commons.Color.accent
      onClicked: root.load()
    }
  }

  Text {
    visible: root.status !== ""
    width: parent.width
    textFormat: Text.PlainText
    text: root.status
    color: root.status === "saved" ? Commons.Color.accent : Commons.Color.urgent
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
    wrapMode: Text.WordWrap
  }

  Text {
    width: parent.width
    textFormat: Text.PlainText
    text: "Save writes generator.json with mode 0600. The key only goes to the provider you chose."
    color: root.faint
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
    wrapMode: Text.WordWrap
  }
}
