import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

Panel {
  id: root
  moduleName: "gmchande.omarig"
  ipcTarget: "gmchande.omarig"

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  readonly property bool acceptsUnderFullscreen: true
  readonly property string homeDir: Quickshell.env("HOME") || ""
  property string binaryPath: homeDir !== "" ? (homeDir + "/.local/bin/omarig") : "omarig"

  property bool stealthMode: false
  property string faceMode: "block"
  property string motionMode: "drift"
  property int brightnessPct: 100
  property bool isLightTheme: false
  property color stop0Color: Commons.Color.accent
  property color stop1Color: Commons.Color.accent
  property color stop2Color: Commons.Color.accent
  property color stop3Color: Commons.Color.accent

  property bool hasGpu: true
  property real headroomLoad: 0.16
  property real cpuTempC: 39.0
  property real cpuLimitC: 95.0
  property real gpuTempC: 29.0
  property real gpuLimitC: 88.0
  property real gpuPowerW: 32.0
  property int vramUsedMib: 1100
  property int vramTotalMib: 12288
  property real nvmeTempC: 34.0
  property real nvmeLimitC: 87.85
  property real memTempC: 33.0
  property real memLimitC: 85.0
  property bool fault: false

  readonly property var faceValues: ["block", "mark", "columns"]

  // Shared single-highlight cursor across keyboard (j/k, h/l, Enter) and mouse hover:
  // 0 = Case lights switch, 1 = Face (Block / Mark / Columns), 2 = Motion (Drift / Still), 3 = Brightness slider.
  property bool cursorActive: false
  property int cursorRow: 0
  property int faceChipIndex: Math.max(0, faceValues.indexOf(faceMode))
  property int motionChipIndex: motionMode === "still" ? 1 : 0
  readonly property int maxRow: stealthMode ? 0 : 3

  onStealthModeChanged: {
    if (stealthMode && cursorRow > 0) cursorRow = 0
  }

  onFaceModeChanged: {
    const idx = faceValues.indexOf(faceMode)
    if (idx >= 0) faceChipIndex = idx
  }

  onMotionModeChanged: {
    motionChipIndex = motionMode === "still" ? 1 : 0
  }

  onOpenedChanged: {
    if (opened) {
      cursorActive = false
      cursorRow = 0
      faceChipIndex = Math.max(0, faceValues.indexOf(faceMode))
      motionChipIndex = motionMode === "still" ? 1 : 0
      refreshStatus()
    }
  }

  function statusCaption() {
    if (root.stealthMode) return strings.t("stealth")
    if (root.fault || root.headroomLoad >= 0.92) return strings.t("limit")
    if (root.headroomLoad >= 0.65) return strings.t("working")
    if (root.headroomLoad >= 0.38) return strings.t("warm")
    return strings.t("cool")
  }

  function runCtl(args) {
    ctlProc.command = [root.binaryPath].concat(args)
    ctlProc.running = true
  }

  function refreshStatus() {
    if (statusProc.running) return
    statusProc.buf = ""
    statusProc.command = [root.binaryPath, "status", "--json"]
    statusProc.running = true
  }

  function toggleStealth() {
    root.stealthMode = !root.stealthMode
    runCtl(["lights", root.stealthMode ? "off" : "theme"])
  }

  function setStealth(nextStealth) {
    if (root.stealthMode === nextStealth) return
    root.stealthMode = nextStealth
    runCtl(["lights", nextStealth ? "off" : "theme"])
  }

  function setFace(mode) {
    const idx = root.faceValues.indexOf(mode)
    const next = idx >= 0 ? mode : "block"
    root.faceChipIndex = Math.max(0, root.faceValues.indexOf(next))
    if (root.faceMode === next) return
    root.faceMode = next
    runCtl(["face", next])
  }

  function cycleFace() {
    const cur = Math.max(0, root.faceValues.indexOf(root.faceMode))
    const next = root.faceValues[(cur + 1) % root.faceValues.length]
    setFace(next)
  }

  function setMotion(mode) {
    const next = (mode === "still") ? "still" : "drift"
    root.motionChipIndex = next === "still" ? 1 : 0
    if (root.motionMode === next) return
    root.motionMode = next
    runCtl(["motion", next])
  }

  function toggleMotion() {
    setMotion(root.motionMode === "drift" ? "still" : "drift")
  }

  function applyBrightness(pct) {
    const clamped = Math.max(10, Math.min(150, Math.round(pct / 10) * 10))
    root.brightnessPct = clamped
    brightnessDebounce.restart()
  }

  function moveCursor(dx, dy) {
    if (!root.cursorActive) {
      root.cursorActive = true
      return
    }
    if (dy !== 0) {
      root.cursorRow = Math.max(0, Math.min(root.maxRow, root.cursorRow + (dy > 0 ? 1 : -1)))
      if (root.cursorRow === 1) root.faceChipIndex = Math.max(0, root.faceValues.indexOf(root.faceMode))
      if (root.cursorRow === 2) root.motionChipIndex = root.motionMode === "still" ? 1 : 0
      return
    }
    if (dx !== 0) {
      if (root.cursorRow === 0) {
        setStealth(dx < 0)
      } else if (root.cursorRow === 1) {
        const nextIdx = Math.max(0, Math.min(root.faceValues.length - 1, root.faceChipIndex + (dx > 0 ? 1 : -1)))
        root.faceChipIndex = nextIdx
        setFace(root.faceValues[nextIdx])
      } else if (root.cursorRow === 2) {
        const nextM = dx < 0 ? 0 : 1
        root.motionChipIndex = nextM
        setMotion(nextM === 0 ? "drift" : "still")
      } else if (root.cursorRow === 3) {
        applyBrightness(root.brightnessPct + (dx > 0 ? 10 : -10))
      }
    }
  }

  function activateCursor() {
    if (!root.cursorActive) {
      root.cursorActive = true
      return
    }
    if (root.cursorRow === 0) {
      toggleStealth()
    } else if (root.cursorRow === 1) {
      const targetFace = root.faceValues[root.faceChipIndex] || "block"
      if (root.faceMode !== targetFace) setFace(targetFace)
      else cycleFace()
    } else if (root.cursorRow === 2) {
      if (root.motionChipIndex === 0 && root.motionMode !== "drift") setMotion("drift")
      else if (root.motionChipIndex === 1 && root.motionMode !== "still") setMotion("still")
      else toggleMotion()
    }
  }

  Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  Timer {
    id: brightnessDebounce
    interval: 80
    repeat: false
    onTriggered: root.runCtl(["brightness", String(root.brightnessPct)])
  }

  Process {
    id: statusProc
    property string buf: ""
    stdout: SplitParser {
      splitMarker: ""
      onRead: data => { statusProc.buf += data }
    }
    onExited: (code) => {
      if (code !== 0 || statusProc.buf.length === 0) return
      try {
        const st = JSON.parse(statusProc.buf)
        if (!st) return
        if (st.state) {
          root.stealthMode = Boolean(st.state.stealth)
          if (st.state.face && root.faceValues.indexOf(st.state.face) >= 0)
            root.faceMode = st.state.face
          if (st.state.motion === "still" || st.state.motion === "drift")
            root.motionMode = st.state.motion
          if (!brightnessDebounce.running && st.state.brightness_pct)
            root.brightnessPct = Number(st.state.brightness_pct)
        }
        if (st.theme && st.theme.mode) {
          root.isLightTheme = (st.theme.mode === "light")
        }
        if (Array.isArray(st.scene_srgb_stops) && st.scene_srgb_stops.length >= 4) {
          root.stop0Color = st.scene_srgb_stops[0]
          root.stop1Color = st.scene_srgb_stops[1]
          root.stop2Color = st.scene_srgb_stops[2]
          root.stop3Color = st.scene_srgb_stops[3]
        }
        if (!st.sense) return
        const s = st.sense
        root.headroomLoad = Number(s.headroom_load || 0)
        root.fault = Boolean(s.fault)
        if (s.cpu_temp_c !== null && s.cpu_temp_c !== undefined) root.cpuTempC = Number(s.cpu_temp_c)
        if (s.cpu_limit_c) root.cpuLimitC = Number(s.cpu_limit_c)
        if (s.nvme_temp_c !== null && s.nvme_temp_c !== undefined) root.nvmeTempC = Number(s.nvme_temp_c)
        if (s.nvme_limit_c) root.nvmeLimitC = Number(s.nvme_limit_c)
        if (s.mem_temp_c !== null && s.mem_temp_c !== undefined) root.memTempC = Number(s.mem_temp_c)
        if (s.mem_limit_c) root.memLimitC = Number(s.mem_limit_c)
        if (s.gpu) {
          root.hasGpu = true
          root.gpuTempC = Number(s.gpu.temp_c || 0)
          root.gpuLimitC = Number(s.gpu.limit_c || 88)
          root.gpuPowerW = Number(s.gpu.power_w || 0)
          root.vramUsedMib = Number(s.gpu.vram_used_mib || 0)
          root.vramTotalMib = Number(s.gpu.vram_total_mib || 12288)
        } else {
          root.hasGpu = false
        }
      } catch (e) {}
    }
  }

  Process { id: ctlProc }
  Process { id: themeSyncProc }

  Connections {
    target: Commons.Color
    function onAccentChanged() {
      themeSyncProc.command = [root.binaryPath, "reload-theme"]
      themeSyncProc.running = true
    }
    function onBackgroundChanged() {
      themeSyncProc.command = [root.binaryPath, "reload-theme"]
      themeSyncProc.running = true
    }
  }

  // Zero idle polling: sample telemetry ONLY while the panel is open.
  Timer {
    interval: 2000
    repeat: true
    running: root.opened
    onTriggered: root.refreshStatus()
  }

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    active: root.fault
    dimmed: root.stealthMode
    tooltipText: strings.t("tooltip")

    iconComponent: Component {
      Canvas {
        id: mark
        width: 64
        height: 64
        antialiasing: true
        layer.enabled: true
        layer.smooth: true
        layer.mipmap: true

        readonly property color strokeCol: button.active && button.useActiveColor
          ? button.activeColor
          : button.foreground
        readonly property real load: root.headroomLoad
        readonly property bool stealth: root.stealthMode

        onStrokeColChanged: requestPaint()
        onLoadChanged: requestPaint()
        onStealthChanged: requestPaint()

        onPaint: {
          const ctx = getContext("2d")
          ctx.reset()

          const cx = 32
          const cy = 33
          const r = 25.0
          const startRad = 135 * Math.PI / 180
          const endRad = 405 * Math.PI / 180

          ctx.beginPath()
          ctx.arc(cx, cy, r, startRad, endRad, false)
          ctx.lineWidth = 5.4
          ctx.lineCap = "round"
          ctx.strokeStyle = mark.strokeCol
          ctx.stroke()

          if (!mark.stealth) {
            const clamped = Math.max(0.18, Math.min(1.0, mark.load))
            const needleRad = startRad + (270 * Math.PI / 180) * clamped
            ctx.beginPath()
            ctx.moveTo(cx, cy)
            ctx.lineTo(cx + Math.cos(needleRad) * 15.2, cy + Math.sin(needleRad) * 15.2)
            ctx.lineWidth = 5.0
            ctx.lineCap = "round"
            ctx.strokeStyle = mark.strokeCol
            ctx.stroke()

            ctx.beginPath()
            ctx.arc(cx, cy, 3.6, 0, Math.PI * 2, false)
            ctx.fillStyle = mark.strokeCol
            ctx.fill()
          }
        }
      }
    }

    onPressed: function(mouseButton) {
      if (mouseButton === Qt.RightButton) {
        root.toggleStealth()
      } else {
        root.toggle()
      }
    }

    onWheelMoved: function(delta) {
      if (delta === 0) return
      if (root.stealthMode && delta > 0) root.setStealth(false)
      root.applyBrightness(root.brightnessPct + (delta > 0 ? 10 : -10))
    }
  }

  KeyboardPanel {
    id: panel
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: panel.loadedContent
    contentWidth: panel.fittedContentWidth(Style.space(356))
    contentHeight: panel.fittedContentHeight(panel.loadedContentHeight)

    content: PanelKeyCatcher {
      id: keyCatcher
      anchors.fill: parent
      implicitHeight: cardCol.implicitHeight
      onMoveRequested: function(dx, dy) { root.moveCursor(dx, dy) }
      onActivateRequested: root.activateCursor()
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }
      onTextKey: function(t) {
        if (t === "s" || t === "S") root.toggleStealth()
        else if (t === "f" || t === "F") root.cycleFace()
        else if (t === "m" || t === "M") root.toggleMotion()
        else if (t === "r" || t === "R") root.refreshStatus()
      }

      Column {
        id: cardCol
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        spacing: Style.space(12)

        Row {
          width: parent.width
          spacing: Style.space(14)

          Face {
            id: liveDial
            width: Style.space(104)
            height: Style.space(104)
            faceKind: root.faceMode
            isLightTheme: root.isLightTheme
            groundColor: Commons.Color.background
            inkColor: Commons.Color.foreground
            accentColor: Commons.Color.accent
            urgentColor: Commons.Color.urgent
            stop0: root.stop0Color
            stop1: root.stop1Color
            stop2: root.stop2Color
            stop3: root.stop3Color
            hasGpu: root.hasGpu
            cpuTempC: root.cpuTempC
            cpuLimitC: root.cpuLimitC
            gpuTempC: root.gpuTempC
            gpuLimitC: root.gpuLimitC
            gpuPowerW: root.gpuPowerW
            vramUsedMib: root.vramUsedMib
            nvmeTempC: root.nvmeTempC
            nvmeLimitC: root.nvmeLimitC
            memTempC: root.memTempC
            memLimitC: root.memLimitC
            fontFamily: Style.font.family
          }

          Column {
            width: parent.width - liveDial.width - Style.space(14)
            anchors.verticalCenter: parent.verticalCenter
            spacing: Style.space(4)

            Text {
              width: parent.width
              elide: Text.ElideRight
              textFormat: Text.PlainText
              text: strings.t("title")
              color: Commons.Color.popups.text
              font.family: Style.font.family
              font.pixelSize: Style.font.title
              font.bold: true
            }

            Text {
              width: parent.width
              elide: Text.ElideRight
              textFormat: Text.PlainText
              text: root.statusCaption()
              color: (root.fault || root.headroomLoad >= 0.92)
                ? Commons.Color.urgent
                : (root.stealthMode ? Qt.darker(Commons.Color.popups.text, 1.4) : Commons.Color.accent)
              font.family: Style.font.family
              font.pixelSize: Style.font.caption
              font.letterSpacing: 1.0
              font.bold: true
            }

            Text {
              visible: root.hasGpu
              width: parent.width
              elide: Text.ElideRight
              textFormat: Text.PlainText
              text: strings.t("power_vram")
                .arg(Commons.I18n.formatNumber(Math.round(root.gpuPowerW)))
                .arg(Commons.I18n.formatNumber(root.vramUsedMib / 1024.0, 1))
                .arg(Commons.I18n.formatNumber(Math.round(root.vramTotalMib / 1024)))
              color: Qt.darker(Commons.Color.popups.text, 1.3)
              font.family: Style.font.family
              font.pixelSize: Style.font.bodySmall
            }
          }
        }

        Column {
          width: parent.width
          spacing: Style.space(8)

          Repeater {
            model: root.hasGpu
              ? [
                  { label: strings.t("cpu"), temp: root.cpuTempC, lim: root.cpuLimitC },
                  { label: strings.t("gpu"), temp: root.gpuTempC, lim: root.gpuLimitC },
                  { label: strings.t("memory"), temp: root.memTempC, lim: root.memLimitC },
                  { label: strings.t("drive"), temp: root.nvmeTempC, lim: root.nvmeLimitC }
                ]
              : [
                  { label: strings.t("cpu"), temp: root.cpuTempC, lim: root.cpuLimitC },
                  { label: strings.t("memory"), temp: root.memTempC, lim: root.memLimitC },
                  { label: strings.t("drive"), temp: root.nvmeTempC, lim: root.nvmeLimitC }
                ]

            delegate: Column {
              required property var modelData
              width: cardCol.width
              spacing: Style.space(3)

              Row {
                width: parent.width
                Text {
                  width: parent.width * 0.65
                  elide: Text.ElideRight
                  textFormat: Text.PlainText
                  text: modelData.label
                  color: Commons.Color.popups.text
                  font.family: Style.font.family
                  font.pixelSize: Style.font.bodySmall
                }
                Text {
                  width: parent.width * 0.35
                  horizontalAlignment: Text.AlignRight
                  textFormat: Text.PlainText
                  text: strings.t("celsius").arg(Commons.I18n.formatNumber(Math.round(modelData.temp)))
                  color: Commons.Color.popups.text
                  font.family: Style.font.family
                  font.pixelSize: Style.font.bodySmall
                }
              }

              Rectangle {
                width: parent.width
                height: Style.space(4)
                radius: Math.min(2, Style.cornerRadius)
                color: Qt.rgba(Commons.Color.foreground.r, Commons.Color.foreground.g, Commons.Color.foreground.b, 0.14)

                Rectangle {
                  readonly property real normLoad: (modelData.temp - 25.0) / Math.max(1.0, modelData.lim - 25.0)
                  width: parent.width * Math.max(0.02, Math.min(1.0, normLoad))
                  height: parent.height
                  radius: parent.radius
                  color: normLoad >= 0.92 ? Commons.Color.urgent : Commons.Color.accent
                  Behavior on width {
                    NumberAnimation { duration: Style.duration(220); easing.type: Easing.OutCubic }
                  }
                }
              }
            }
          }
        }

        PanelSeparator { width: parent.width }

        // Row 0: Case lights toggle
        Item {
          width: parent.width
          implicitHeight: Math.max(lightsLabel.implicitHeight, lightsSwitch.implicitHeight) + Style.space(4)

          MouseArea {
            anchors.left: parent.left
            anchors.right: lightsSwitch.left
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            hoverEnabled: true
            onEntered: {
              root.cursorActive = true
              root.cursorRow = 0
            }
            onClicked: root.toggleStealth()
          }

          Text {
            id: lightsLabel
            anchors.left: parent.left
            anchors.right: lightsSwitch.left
            anchors.rightMargin: Style.space(8)
            anchors.verticalCenter: parent.verticalCenter
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: strings.t("lights")
            color: Commons.Color.popups.text
            font.family: Style.font.family
            font.pixelSize: Style.font.body
          }

          ToggleSwitch {
            id: lightsSwitch
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            checked: !root.stealthMode
            trackHeight: Math.round(lightsLabel.font.pixelSize * 1.2)
            cursorPad: Style.space(3)
            hasCursor: root.cursorActive && root.cursorRow === 0
            onHovered: function(h) {
              if (h) {
                root.cursorActive = true
                root.cursorRow = 0
              }
            }
            onToggled: root.toggleStealth()
          }
        }

        // Row 1: Face (Block / Mark / Columns)
        Item {
          visible: !root.stealthMode
          width: parent.width
          implicitHeight: Math.max(faceLabel.implicitHeight, faceGroup.implicitHeight) + Style.space(4)

          Text {
            id: faceLabel
            anchors.left: parent.left
            anchors.right: faceGroup.left
            anchors.rightMargin: Style.space(8)
            anchors.verticalCenter: parent.verticalCenter
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: strings.t("face")
            color: Commons.Color.popups.text
            font.family: Style.font.family
            font.pixelSize: Style.font.body
          }

          ButtonGroup {
            id: faceGroup
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            focusable: false
            fontSize: Style.font.bodySmall
            options: [
              { value: "block", label: strings.t("block") },
              { value: "mark", label: strings.t("mark") },
              { value: "columns", label: strings.t("columns") }
            ]
            value: root.faceMode
            cursorIndex: (root.cursorActive && root.cursorRow === 1) ? root.faceChipIndex : -1
            onHovered: function(idx, isHovered) {
              if (isHovered) {
                root.cursorActive = true
                root.cursorRow = 1
                root.faceChipIndex = idx
              }
            }
            onChanged: function(val) {
              root.cursorActive = true
              root.cursorRow = 1
              root.setFace(val)
            }
          }
        }

        // Row 2: Motion (Drift / Still)
        Item {
          visible: !root.stealthMode
          width: parent.width
          implicitHeight: Math.max(motionLabel.implicitHeight, motionGroup.implicitHeight) + Style.space(4)

          Text {
            id: motionLabel
            anchors.left: parent.left
            anchors.right: motionGroup.left
            anchors.rightMargin: Style.space(8)
            anchors.verticalCenter: parent.verticalCenter
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: strings.t("motion")
            color: Commons.Color.popups.text
            font.family: Style.font.family
            font.pixelSize: Style.font.body
          }

          ButtonGroup {
            id: motionGroup
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            focusable: false
            fontSize: Style.font.bodySmall
            options: [
              { value: "drift", label: strings.t("drift") },
              { value: "still", label: strings.t("still") }
            ]
            value: root.motionMode
            cursorIndex: (root.cursorActive && root.cursorRow === 2) ? root.motionChipIndex : -1
            onHovered: function(idx, isHovered) {
              if (isHovered) {
                root.cursorActive = true
                root.cursorRow = 2
                root.motionChipIndex = idx
              }
            }
            onChanged: function(val) {
              root.cursorActive = true
              root.cursorRow = 2
              root.setMotion(val)
            }
          }
        }

        // Row 3: Brightness slider
        Column {
          visible: !root.stealthMode
          width: parent.width
          spacing: Style.space(4)

          Item {
            width: parent.width
            implicitHeight: Math.max(brightnessLabel.implicitHeight, brightnessValText.implicitHeight)

            Text {
              id: brightnessLabel
              anchors.left: parent.left
              anchors.right: brightnessValText.left
              anchors.rightMargin: Style.space(8)
              anchors.verticalCenter: parent.verticalCenter
              elide: Text.ElideRight
              textFormat: Text.PlainText
              text: strings.t("brightness")
              color: Commons.Color.popups.text
              font.family: Style.font.family
              font.pixelSize: Style.font.body
            }

            Text {
              id: brightnessValText
              anchors.right: parent.right
              anchors.verticalCenter: parent.verticalCenter
              textFormat: Text.PlainText
              text: strings.t("percent").arg(Commons.I18n.formatNumber(
                brightnessSlider.dragging ? Math.round(brightnessSlider.liveValue) : root.brightnessPct
              ))
              color: Qt.darker(Commons.Color.popups.text, 1.3)
              font.family: Style.font.family
              font.pixelSize: Style.font.caption
              font.bold: true
            }
          }

          CursorSurface {
            width: parent.width
            height: brightnessSlider.implicitHeight + Style.spacing.controlGap
            hasCursor: root.cursorActive && root.cursorRow === 3
            outline: true

            PanelSlider {
              id: brightnessSlider
              bar: root.bar
              anchors.fill: parent
              anchors.leftMargin: Style.space(6)
              anchors.rightMargin: Style.space(6)
              minimum: 10
              maximum: 150
              step: 10
              integer: true
              fillColor: Commons.Color.accent
              value: root.brightnessPct
              onMoved: function(v) {
                root.cursorActive = true
                root.cursorRow = 3
                root.applyBrightness(v)
              }
              onReleased: function(v) {
                root.cursorActive = true
                root.cursorRow = 3
                root.applyBrightness(v)
              }
            }

            HoverHandler {
              onHoveredChanged: {
                if (hovered) {
                  root.cursorActive = true
                  root.cursorRow = 3
                }
              }
            }
          }
        }
      }
    }
  }
}
