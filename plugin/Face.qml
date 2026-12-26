import QtQuick
import qs.Commons

// Pure (ink, sense) 480x480 circular headroom dial component.
// Takes palette stops and normalized load directly so it renders identically
// inside the desktop panel and under fixture replay.
Item {
  id: face
  width: 480
  height: 480

  property color groundColor: "#1a1b26"
  property color inkColor: "#c0caf5"
  property color accentColor: "#7aa2f7"
  property color arcMidColor: "#bb9af7"
  property color arcTipColor: "#ff9e64"
  property color urgentColor: "#f7768e"
  property real headroomLoad: 0.12
  property int hottestCelsius: 38
  property bool showNumeral: false
  property bool fault: false
  property string formattedNumeral: String(hottestCelsius) + "°"
  property string fontFamily: Style.font.family

  property real animatedLoad: headroomLoad
  Behavior on animatedLoad {
    NumberAnimation { duration: Style.duration(220); easing.type: Easing.OutCubic }
  }

  onGroundColorChanged: dialCanvas.requestPaint()
  onInkColorChanged: dialCanvas.requestPaint()
  onAccentColorChanged: dialCanvas.requestPaint()
  onArcMidColorChanged: dialCanvas.requestPaint()
  onArcTipColorChanged: dialCanvas.requestPaint()
  onUrgentColorChanged: dialCanvas.requestPaint()
  onAnimatedLoadChanged: dialCanvas.requestPaint()
  onFaultChanged: dialCanvas.requestPaint()

  Rectangle {
    anchors.fill: parent
    radius: width * 0.5
    color: face.fault ? face.urgentColor : face.groundColor
  }

  Canvas {
    id: dialCanvas
    anchors.fill: parent
    antialiasing: true

    onPaint: {
      const ctx = getContext("2d")
      const w = width
      const h = height
      const s = w / 480.0
      ctx.reset()

      const cx = w * 0.5
      const cy = h * 0.5
      const startRad = 135.0 * Math.PI / 180.0
      const sweepRad = 270.0 * Math.PI / 180.0
      const load = Math.max(0.0, Math.min(1.0, face.animatedLoad))
      const needleRad = startRad + sweepRad * load

      // Outer 270-degree track arc
      ctx.beginPath()
      ctx.arc(cx, cy, 204 * s, startRad, startRad + sweepRad, false)
      ctx.lineWidth = 1.6 * s
      ctx.strokeStyle = Qt.rgba(face.inkColor.r, face.inkColor.g, face.inkColor.b, 0.18)
      ctx.stroke()

      // Active multi-stop Scene Chord headroom arc
      if (load > 0.005) {
        if (face.fault) {
          ctx.beginPath()
          ctx.arc(cx, cy, 204 * s, startRad, needleRad, false)
          ctx.lineWidth = 3.0 * s
          ctx.strokeStyle = face.urgentColor
          ctx.stroke()
        } else {
          const segs = 24
          for (let k = 0; k < segs; k++) {
            const t0 = k / segs
            const t1 = (k + 1) / segs
            const a0 = startRad + (needleRad - startRad) * t0
            const a1 = startRad + (needleRad - startRad) * t1 + 0.01
            const tm = (t0 + t1) * 0.5
            let c
            if (tm < 0.5) {
              const u = tm * 2.0
              c = Qt.rgba(
                face.accentColor.r * (1 - u) + face.arcMidColor.r * u,
                face.accentColor.g * (1 - u) + face.arcMidColor.g * u,
                face.accentColor.b * (1 - u) + face.arcMidColor.b * u,
                1.0
              )
            } else {
              const u = (tm - 0.5) * 2.0
              c = Qt.rgba(
                face.arcMidColor.r * (1 - u) + face.arcTipColor.r * u,
                face.arcMidColor.g * (1 - u) + face.arcTipColor.g * u,
                face.arcMidColor.b * (1 - u) + face.arcTipColor.b * u,
                1.0
              )
            }
            ctx.beginPath()
            ctx.arc(cx, cy, 204 * s, a0, a1, false)
            ctx.lineWidth = 3.0 * s
            ctx.strokeStyle = c
            ctx.stroke()
          }
        }
      }

      // 37 radial ticks; major every 9 ticks; limit wall at tick 36
      for (let i = 0; i <= 36; i++) {
        const rad = startRad + (i / 36.0) * sweepRad
        const ux = Math.cos(rad)
        const uy = Math.sin(rad)
        const isWall = (i === 36)
        const isMajor = (i % 9 === 0)
        const rOuter = 196 * s
        const rInner = isWall ? 172 * s : (isMajor ? 176 * s : 184 * s)

        ctx.beginPath()
        ctx.moveTo(cx + ux * rInner, cy + uy * rInner)
        ctx.lineTo(cx + ux * rOuter, cy + uy * rOuter)
        ctx.lineWidth = (isWall ? 3.2 : (isMajor ? 2.0 : 1.2)) * s
        ctx.strokeStyle = isWall
          ? face.urgentColor
          : Qt.rgba(face.inkColor.r, face.inkColor.g, face.inkColor.b, isMajor ? 0.58 : 0.24)
        ctx.stroke()
      }

      // Hubless gradient needle
      const nx0 = cx + Math.cos(needleRad) * 36 * s
      const ny0 = cy + Math.sin(needleRad) * 36 * s
      const nx1 = cx + Math.cos(needleRad) * 186 * s
      const ny1 = cy + Math.sin(needleRad) * 186 * s
      const grad = ctx.createLinearGradient(nx0, ny0, nx1, ny1)
      grad.addColorStop(0.0, face.fault ? face.urgentColor : face.arcMidColor)
      grad.addColorStop(1.0, face.fault ? face.urgentColor : face.arcTipColor)

      ctx.beginPath()
      ctx.moveTo(nx0, ny0)
      ctx.lineTo(nx1, ny1)
      ctx.lineWidth = 3.5 * s
      ctx.lineCap = "round"
      ctx.strokeStyle = grad
      ctx.stroke()

      // Minimal open center ring
      ctx.beginPath()
      ctx.arc(cx, cy, 8 * s, 0, Math.PI * 2.0, false)
      ctx.lineWidth = 1.5 * s
      ctx.strokeStyle = Qt.rgba(face.inkColor.r, face.inkColor.g, face.inkColor.b, 0.55)
      ctx.stroke()
    }
  }

  Text {
    visible: face.showNumeral
    anchors.horizontalCenter: parent.horizontalCenter
    y: parent.height * 0.67
    textFormat: Text.PlainText
    text: face.formattedNumeral
    color: face.inkColor
    font.family: face.fontFamily
    font.pixelSize: Math.max(14, Math.round(parent.height * 0.12))
    font.bold: true
  }
}
