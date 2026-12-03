import QtQuick
import Quickshell
import Quickshell.Wayland
import qs.Commons
import qs.Commons as Commons

// The desktop dashboard: three quiet tiles on the bottom layer, right edge.
// It takes no input at all (empty mask, exclusiveZone 0), so every click lands
// on the wallpaper or the windows above it. Interaction stays in the panel.
Item {
  id: root

  property var shell: null
  property var manifest: null
  // Injected by the shell's panel loader from the service plugin.
  property var service: null

  readonly property bool surfaceVisible: root.service ? root.service.desktopEnabled === true : false
  readonly property bool online: root.service ? root.service.connected === true : false

  // Service-independent colors, so the palette is safe before the service is
  // injected. The dim/faint steps match NewsView.
  readonly property var tint: {
    var foreground = Commons.Color.foreground
    return {
      foreground: foreground,
      dim: Qt.darker(foreground, 1.5),
      faint: Qt.darker(foreground, 1.9),
      accent: Commons.Color.accent
    }
  }

  // Every value is guarded: the surface loads at startup, before the service
  // has answered (or with no service at all).
  readonly property int due: root.service ? Math.max(0, root.service.due || 0) : 0
  readonly property string nextConcept: root.service ? String(root.service.nextConcept || "") : ""
  readonly property string nextTrack: root.service ? String(root.service.nextTrack || "") : ""
  readonly property int reviews7d: root.service ? Math.max(0, root.service.reviews7d || 0) : 0
  readonly property int streakDays: root.service ? Math.max(0, root.service.streakDays || 0) : 0
  readonly property var headlines: {
    if (!root.service || !Array.isArray(root.service.news)) return []
    return root.service.news.slice(0, 3)
  }

  function ageLabel(sec) {
    var s = Number(sec)
    if (!isFinite(s) || s < 60) return "now"
    if (s < 3600) return Math.floor(s / 60) + "m"
    if (s < 86400) return Math.floor(s / 3600) + "h"
    return Math.floor(s / 86400) + "d"
  }

  Variants {
    model: Quickshell.screens

    delegate: Component {
      PanelWindow {
        required property var modelData

        screen: modelData
        visible: root.surfaceVisible
        color: "transparent"
        anchors {
          top: true
          bottom: true
          left: true
          right: true
        }

        WlrLayershell.namespace: "devdigest-desktop"
        WlrLayershell.layer: WlrLayer.Bottom
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        // Normal + exclusiveZone 0 places this surface inside the area the bar
        // reserved, without reserving an edge of its own.
        exclusionMode: ExclusionMode.Normal
        exclusiveZone: 0
        // Empty input region: nothing on this surface may take a click.
        mask: Region {}

        Column {
          anchors.top: parent.top
          anchors.right: parent.right
          anchors.topMargin: Style.gapsOut
          anchors.rightMargin: Style.gapsOut
          width: Style.space(420)
          spacing: Style.space(12)

          DesktopTile {
            title: "TODAY"

            Text {
              width: parent.width
              visible: !root.online
              textFormat: Text.PlainText
              text: "core offline"
              color: root.tint.dim
              font.family: Style.font.family
              font.pixelSize: Style.font.body
            }

            Text {
              width: parent.width
              visible: root.online && !(root.due === 0 && root.nextConcept === "")
              textFormat: Text.PlainText
              text: String(root.due) + " due"
              color: root.tint.foreground
              font.family: Style.font.family
              font.pixelSize: Style.font.display
            }

            Text {
              width: parent.width
              visible: root.online && root.due === 0 && root.nextConcept === ""
              textFormat: Text.PlainText
              text: "Nothing queued right now."
              color: root.tint.dim
              font.family: Style.font.family
              font.pixelSize: Style.font.body
              wrapMode: Text.WordWrap
            }

            Text {
              width: parent.width
              visible: root.online && root.nextConcept !== ""
              textFormat: Text.PlainText
              text: root.nextTrack.toUpperCase()
              color: root.tint.dim
              font.family: Style.font.family
              font.pixelSize: Style.font.caption
              font.letterSpacing: 1
            }

            Text {
              width: parent.width
              visible: root.online && root.nextConcept !== ""
              textFormat: Text.PlainText
              text: root.nextConcept
              color: root.tint.foreground
              font.family: Style.font.family
              font.pixelSize: Style.font.subtitle
              wrapMode: Text.WordWrap
              maximumLineCount: 2
              elide: Text.ElideRight
            }
          }

          DesktopTile {
            title: "HEADLINES"

            Repeater {
              model: root.headlines

              delegate: Column {
                id: headline
                required property var modelData
                width: parent ? parent.width : 0
                spacing: Style.space(2)

                Text {
                  width: parent.width
                  textFormat: Text.PlainText
                  text: String(headline.modelData.title || "")
                  color: root.tint.foreground
                  font.family: Style.font.family
                  font.pixelSize: Style.font.body
                  wrapMode: Text.WordWrap
                  maximumLineCount: 2
                  elide: Text.ElideRight
                }

                Text {
                  width: parent.width
                  textFormat: Text.PlainText
                  text: String(headline.modelData.source || "").toUpperCase()
                    + " · " + root.ageLabel(headline.modelData.age_sec)
                  color: root.tint.dim
                  font.family: Style.font.family
                  font.pixelSize: Style.font.caption
                  elide: Text.ElideRight
                }
              }
            }

            Text {
              width: parent.width
              visible: root.headlines.length === 0
              textFormat: Text.PlainText
              text: "No headlines yet."
              color: root.tint.dim
              font.family: Style.font.family
              font.pixelSize: Style.font.body
            }
          }

          DesktopTile {
            title: "PROGRESS"

            Text {
              width: parent.width
              visible: root.reviews7d > 0 || root.streakDays > 0
              textFormat: Text.PlainText
              text: String(root.reviews7d)
                + (root.reviews7d === 1 ? " review this week" : " reviews this week")
              color: root.tint.foreground
              font.family: Style.font.family
              font.pixelSize: Style.font.subtitle
            }

            Text {
              width: parent.width
              visible: root.reviews7d > 0 || root.streakDays > 0
              textFormat: Text.PlainText
              text: String(root.streakDays) + " day streak"
              color: root.tint.foreground
              font.family: Style.font.family
              font.pixelSize: Style.font.subtitle
            }

            Text {
              width: parent.width
              visible: root.reviews7d === 0 && root.streakDays === 0
              textFormat: Text.PlainText
              text: "Your first lesson starts the streak."
              color: root.tint.dim
              font.family: Style.font.family
              font.pixelSize: Style.font.body
              wrapMode: Text.WordWrap
            }
          }
        }
      }
    }
  }
}
