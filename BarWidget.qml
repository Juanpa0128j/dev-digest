import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

// One glyph for the digest. The service owns the state; this hands the popup
// its bar, settings and service, and is what a click lands on.
BarWidget {
  id: root
  moduleName: "io.github.juanpa0128j.dev-digest"

  readonly property var core: bar && bar.shell && typeof bar.shell.serviceFor === "function"
    ? bar.shell.serviceFor("io.github.juanpa0128j.dev-digest") : null

  readonly property bool showDue: setting("showDue", true) !== false
  readonly property bool linked: !!core && core.connected === true
  readonly property bool built: !!core && core.coreBuilt === true
  readonly property int due: core ? core.due : 0
  readonly property bool dueVisible: showDue && due > 0
  readonly property int unread: core ? Math.max(0, core.unread || 0) : 0

  readonly property string tooltip: {
    if (!core || !built) return "Dev Digest — core not built"
    if (!linked) return "Dev Digest — offline"
    var parts = []
    if (due > 0) parts.push(due + " due")
    if (unread > 0) parts.push(unread + " new")
    return parts.length > 0 ? "Dev Digest — " + parts.join(" · ") : "Dev Digest"
  }

  // Shape contract for shell.summon/hide/toggle routing: Bar.findPanelWidget
  // requires open/close/opened on the bar-widget root.
  readonly property bool opened: panelLoader.item ? panelLoader.item.opened === true : false

  function open() {
    if (panelLoader.item) panelLoader.item.open()
  }

  function close() {
    if (panelLoader.item) panelLoader.item.close()
  }

  function toggle() {
    if (panelLoader.item) panelLoader.item.toggle()
  }

  function pushSettings() {
    if (!root.core) return
    root.core.newPerDay = Math.max(0, parseInt(root.setting("newPerDay", 3), 10) || 3)
    root.core.desktopEnabled = root.setting("desktop", false) === true
    root.core.notifyDaily = root.setting("notifyDaily", false) === true
  }

  function refresh() {
    if (!root.core) return
    root.core.refresh()
    if (typeof root.core.refreshNews === "function") root.core.refreshNews()
  }

  function injectPanel() {
    var target = panelLoader.item
    if (!target) return
    if ("bar" in target) target.bar = root.bar
    if ("settings" in target) target.settings = root.settings
    if ("anchorItem" in target) target.anchorItem = button
    if ("hostWidget" in target) target.hostWidget = root
    if ("service" in target) target.service = root.core
  }

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  onBarChanged: injectPanel()
  onSettingsChanged: { root.injectPanel(); root.pushSettings() }
  onCoreChanged: { root.injectPanel(); root.pushSettings() }
  Component.onCompleted: root.pushSettings()

  Loader {
    id: panelLoader
    active: true
    source: Qt.resolvedUrl("Panel.qml")
    visible: false
    onLoaded: {
      root.injectPanel()
      Qt.callLater(root.injectPanel)
    }
  }

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    // nf-md-head_lightbulb (U+F1344), already in the Nerd Font the bar uses.
    text: "\u{f1344}"
    slotSize: Style.bar.statusSlot
    dimmed: !root.built
    tooltipText: root.tooltip

    // Due marker at the glyph's top-right corner, ringed in the bar color so
    // it reads over the glyph's stroke.
    Rectangle {
      visible: root.dueVisible
      width: Style.space(5)
      height: width
      radius: width / 2
      color: Commons.Color.accent
      border.color: Commons.Color.bar.background
      border.width: 1
      anchors.horizontalCenter: parent.horizontalCenter
      anchors.verticalCenter: parent.verticalCenter
      anchors.horizontalCenterOffset: Style.bar.iconCanvas * 0.42
      anchors.verticalCenterOffset: -Style.bar.iconCanvas * 0.42
    }

    onPressed: function(buttonCode) {
      if (buttonCode === Qt.RightButton) root.refresh()
      else root.toggle()
    }
  }
}
