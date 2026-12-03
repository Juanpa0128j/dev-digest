import QtQuick
import qs.Commons
import qs.Commons as Commons

// One calm dashboard card. The desktop surface is visual only, so this is a
// plain rectangle and a column: a small-caps title, then whatever the tile puts
// inside it. No input handlers belong here or in anything it holds.
Rectangle {
  id: root

  property string title: ""

  readonly property int inset: Style.space(14)

  width: parent ? parent.width : 0
  height: column.implicitHeight + root.inset * 2
  radius: Style.cornerRadius
  color: Style.selectedFill
  border.width: Style.spacing.hairline
  border.color: Style.normalBorderFor(Commons.Color.foreground, Commons.Color.accent, Commons.Color.urgent)

  default property alias contentData: column.data

  Column {
    id: column
    x: root.inset
    y: root.inset
    width: Math.max(0, root.width - root.inset * 2)
    spacing: Style.space(6)

    Text {
      width: parent.width
      textFormat: Text.PlainText
      text: root.title
      color: Commons.Color.accent
      font.family: Style.font.family
      font.pixelSize: Style.font.caption
      font.letterSpacing: 1
    }
  }
}
