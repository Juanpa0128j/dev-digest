import QtQuick
import qs.Commons
import qs.Commons as Commons

// Headlines from the core's feed cache. Feed text is untrusted, so every Text
// here is PlainText. The list scrolls itself; the panel only forwards moves.
Column {
  id: root

  property var service: null
  property color foreground: Commons.Color.foreground
  property string fontFamily: Style.font.family
  property int selected: 0

  readonly property var items: root.service ? (root.service.news || []) : []
  readonly property bool loading: root.service ? root.service.newsLoading === true : false
  readonly property bool refreshing: root.service ? root.service.newsRefreshing === true : false
  readonly property string errorText: root.service ? String(root.service.newsError || "") : ""

  readonly property color dim: Qt.darker(root.foreground, 1.5)
  readonly property color faint: Qt.darker(root.foreground, 1.9)
  readonly property color selectedFill: Style.selectedFillFor(root.foreground, Commons.Color.accent)
  readonly property color hoverFill: Style.hoverFillFor(root.foreground, Commons.Color.accent)

  spacing: Style.space(8)

  onItemsChanged: {
    if (root.selected >= root.items.length)
      root.selected = Math.max(0, root.items.length - 1)
    Qt.callLater(root.ensureVisible)
  }
  onSelectedChanged: Qt.callLater(root.ensureVisible)
  onVisibleChanged: {
    if (root.visible) Qt.callLater(root.ensureVisible)
  }

  function ensureVisible() {
    if (root.items.length > 0)
      list.positionViewAtIndex(root.selected, ListView.Contain)
  }

  function moveSelection(dy) {
    if (root.items.length === 0) return
    var step = dy !== 0 ? dy : 1
    root.selected = Math.max(0, Math.min(root.items.length - 1, root.selected + step))
  }

  function activate() {
    if (root.selected < 0 || root.selected >= root.items.length) return
    var item = root.items[root.selected] || ({})
    var url = String(item.url || "")
    if (url.toLowerCase().indexOf("https://") !== 0) return
    // Opening a story schedules a recall card for tomorrow.
    if (item.id && root.service && typeof root.service.touchItem === "function")
      root.service.touchItem(item.id)
    Qt.openUrlExternally(url)
  }

  function ageLabel(sec) {
    var s = Number(sec)
    if (!isFinite(s) || s < 60) return "now"
    if (s < 3600) return Math.floor(s / 60) + "m"
    if (s < 86400) return Math.floor(s / 3600) + "h"
    return Math.floor(s / 86400) + "d"
  }

  Text {
    width: parent.width
    visible: root.refreshing || root.errorText !== ""
    textFormat: Text.PlainText
    text: root.refreshing ? "refreshing…" : root.errorText
    color: root.errorText !== "" ? Commons.Color.urgent : root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
    elide: Text.ElideRight
  }

  ListView {
    id: list
    width: parent.width
    height: Math.min(contentHeight, Style.space(340))
    clip: true
    spacing: Style.space(2)
    boundsBehavior: Flickable.StopAtBounds
    interactive: contentHeight > height
    model: root.items

    delegate: Rectangle {
      id: row
      required property var modelData
      required property int index

      readonly property bool isSelected: root.selected === row.index
      readonly property string title: String(row.modelData.title || "")
      readonly property string source: String(row.modelData.source || "").toUpperCase()

      width: list.width
      height: rowColumn.implicitHeight + Style.space(20)
      radius: Style.cornerRadius
      color: row.isSelected ? root.selectedFill
        : rowMouse.containsMouse ? root.hoverFill
        : "transparent"

      Rectangle {
        visible: row.isSelected
        width: Style.spacing.hairline
        height: parent.height - Style.space(8)
        radius: width / 2
        color: Commons.Color.accent
        anchors.left: parent.left
        anchors.verticalCenter: parent.verticalCenter
      }

      Column {
        id: rowColumn
        x: Style.space(10)
        y: Style.space(10)
        width: row.width - Style.space(20)
        spacing: Style.space(4)

        Text {
          width: parent.width
          textFormat: Text.PlainText
          text: row.title
          color: root.foreground
          font.family: root.fontFamily
          font.pixelSize: Style.font.body
          wrapMode: Text.WordWrap
          maximumLineCount: 2
          elide: Text.ElideRight
        }

        Text {
          width: parent.width
          textFormat: Text.PlainText
          text: row.source + " · " + root.ageLabel(row.modelData.age_sec)
          color: root.dim
          font.family: root.fontFamily
          font.pixelSize: Style.font.caption
          elide: Text.ElideRight
        }
      }

      MouseArea {
        id: rowMouse
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: root.selected = row.index
        onDoubleClicked: {
          root.selected = row.index
          root.activate()
        }
      }
    }
  }

  Text {
    visible: root.loading && root.items.length === 0
    width: parent.width
    textFormat: Text.PlainText
    text: "Loading…"
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.body
  }

  Text {
    visible: !root.loading && root.items.length === 0
    width: parent.width
    textFormat: Text.PlainText
    text: "No news yet. Press r to refresh."
    color: root.dim
    font.family: root.fontFamily
    font.pixelSize: Style.font.body
    wrapMode: Text.WordWrap
  }

  Text {
    width: parent.width
    textFormat: Text.PlainText
    text: "j/k move · enter open · r refresh · tab lessons"
    color: root.faint
    font.family: root.fontFamily
    font.pixelSize: Style.font.caption
    wrapMode: Text.WordWrap
  }
}
