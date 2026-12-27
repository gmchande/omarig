import QtQuick
import qs.Commons

// Pure 480x480 circular face preview matching src/dial_plate.rs (Block, Mark, Columns).
Item {
  id: face
  width: 480
  height: 480

  property string faceKind: "block"
  property bool isLightTheme: false
  property color groundColor: "#1a1b26"
  property color inkColor: "#c0caf5"
  property color accentColor: "#7aa2f7"
  property color urgentColor: "#f7768e"
  property color stop0: "#7831f7"
  property color stop1: "#ff3359"
  property color stop2: "#ff7f33"
  property color stop3: "#3171f7"

  property bool hasGpu: true
  property real cpuTempC: 41.0
  property real cpuLimitC: 95.0
  property real gpuTempC: 32.0
  property real gpuLimitC: 88.0
  property real gpuPowerW: 38.0
  property int vramUsedMib: 1638
  property real nvmeTempC: 35.0
  property real nvmeLimitC: 87.85
  property real memTempC: 33.0
  property real memLimitC: 85.0
  property string fontFamily: Style.font.family

  onFaceKindChanged: dialCanvas.requestPaint()
  onIsLightThemeChanged: dialCanvas.requestPaint()
  onGroundColorChanged: dialCanvas.requestPaint()
  onInkColorChanged: dialCanvas.requestPaint()
  onAccentColorChanged: dialCanvas.requestPaint()
  onUrgentColorChanged: dialCanvas.requestPaint()
  onStop0Changed: dialCanvas.requestPaint()
  onStop1Changed: dialCanvas.requestPaint()
  onStop2Changed: dialCanvas.requestPaint()
  onStop3Changed: dialCanvas.requestPaint()
  onHasGpuChanged: dialCanvas.requestPaint()
  onCpuTempCChanged: dialCanvas.requestPaint()
  onCpuLimitCChanged: dialCanvas.requestPaint()
  onGpuTempCChanged: dialCanvas.requestPaint()
  onGpuLimitCChanged: dialCanvas.requestPaint()
  onGpuPowerWChanged: dialCanvas.requestPaint()
  onVramUsedMibChanged: dialCanvas.requestPaint()
  onNvmeTempCChanged: dialCanvas.requestPaint()
  onNvmeLimitCChanged: dialCanvas.requestPaint()
  onMemTempCChanged: dialCanvas.requestPaint()
  onMemLimitCChanged: dialCanvas.requestPaint()
  onFontFamilyChanged: dialCanvas.requestPaint()

  Rectangle {
    id: clipMask
    anchors.fill: parent
    radius: width * 0.5
    color: face.groundColor
    clip: true

    Canvas {
      id: dialCanvas
      anchors.fill: parent
      antialiasing: true

      function mixCol(a, b, t) {
        return Qt.rgba(
          a.r + (b.r - a.r) * t,
          a.g + (b.g - a.g) * t,
          a.b + (b.b - a.b) * t,
          1.0
        )
      }

      function linChan(u) {
        return u <= 0.04045 ? (u / 12.92) : Math.pow((u + 0.055) / 1.055, 2.4)
      }

      function lum(c) {
        return 0.2126 * linChan(c.r) + 0.7152 * linChan(c.g) + 0.0722 * linChan(c.b)
      }

      function contrastRatio(a, b) {
        const x = lum(a)
        const y = lum(b)
        return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
      }

      function stopCol(t) {
        const idx = Math.max(0, Math.min(3, Math.floor(t * 4)))
        if (idx === 0) return face.stop0
        if (idx === 1) return face.stop1
        if (idx === 2) return face.stop2
        return face.stop3
      }

      function litCol(t) {
        const s = stopCol(t)
        return face.isLightTheme ? mixCol(s, face.inkColor, 0.18) : s
      }

      function dimCol(t) {
        return mixCol(face.groundColor, litCol(t), 0.24)
      }

      function onRedCol() {
        return contrastRatio(face.groundColor, face.urgentColor) >= contrastRatio(face.inkColor, face.urgentColor)
          ? face.groundColor
          : face.inkColor
      }

      function share(v, lim) {
        return Math.max(0.0, Math.min(1.0, (v - 25.0) / Math.max(1.0, lim - 25.0)))
      }

      function makeReading(name, v, lim) {
        const f = share(v, lim)
        return { name: name, v: v, f: f, hot: f >= 0.98, limit: lim }
      }

      function walkGrid(points) {
        const path = [points[0]]
        for (let i = 1; i < points.length; i++) {
          const tx = points[i][0]
          const ty = points[i][1]
          let cx = path[path.length - 1][0]
          let cy = path[path.length - 1][1]
          while (cx !== tx || cy !== ty) {
            cx += Math.sign(tx - cx)
            cy += Math.sign(ty - cy)
            path.push([cx, cy])
          }
        }
        return path
      }

      onPaint: {
        const ctx = getContext("2d")
        const w = width
        const h = height
        if (w <= 0 || h <= 0) return
        const s = w / 480.0
        ctx.reset()

        // Clip strictly to the 240px circular glass opening
        ctx.save()
        ctx.beginPath()
        ctx.arc(w * 0.5, h * 0.5, w * 0.5, 0, Math.PI * 2, false)
        ctx.clip()

        ctx.translate(w * 0.5, h * 0.5)
        ctx.scale(s, s)

        const CAP = 0.73
        const setFont = function(px) {
          ctx.font = "bold " + Math.round(px) + "px \"" + face.fontFamily + "\", monospace"
          const m = ctx.measureText("0").width
          return m > 0 ? m : (px * 0.6)
        }
        const fillRect = function(x, y, rw, rh, col) {
          ctx.fillStyle = col
          ctx.fillRect(x, y, rw, rh)
        }
        const drawRow = function(parts, x, y, size, align, track) {
          const tr = track || 0
          const step = setFont(size) + tr
          let count = 0
          for (let i = 0; i < parts.length; i++) count += parts[i][0].length
          if (count === 0) return
          const totalW = count * step - tr
          let left = x - totalW * ((align || 0) + 1) * 0.5
          const base = Math.round(y + CAP * size)
          for (let i = 0; i < parts.length; i++) {
            const txt = parts[i][0]
            ctx.fillStyle = parts[i][1]
            for (let k = 0; k < txt.length; k++) {
              ctx.fillText(txt[k], Math.round(left), base)
              left += step
            }
          }
        }
        const drawTemp = function(r, x, y, size, align, pad) {
          const digits = String(Math.round(r.v))
          const step = setFont(size)
          const tw = digits.length * step + 0.3 * size
          const al = align || 0
          const left = al < 0 ? x : (al > 0 ? (x - tw) : (x - tw * 0.5 + 0.07 * size))
          const base = Math.round(y + CAP * size)
          if (pad && r.hot) {
            fillRect(Math.round(left - pad), y - pad, Math.round(tw + pad * 2), base - y + pad * 2, face.urgentColor)
          }
          ctx.fillStyle = r.hot ? onRedCol() : face.inkColor
          for (let i = 0; i < digits.length; i++) {
            ctx.fillText(digits[i], Math.round(left + i * step), base)
          }
          setFont(size * 0.6)
          ctx.fillText("°", Math.round(left + digits.length * step - 0.04 * size), Math.round(y + CAP * size * 0.6))
        }
        const drawLabel = function(r, x, y, size, align, filled) {
          const isFilled = (filled === undefined) ? true : filled
          drawRow([[r.name, (r.hot && isFilled) ? onRedCol() : face.accentColor]], x, y, size, align || 0, 4)
        }

        fillRect(-240, -240, 480, 480, face.groundColor)

        const a = makeReading("CPU", face.cpuTempC, face.cpuLimitC)
        const b = face.hasGpu
          ? makeReading("GPU", face.gpuTempC, face.gpuLimitC)
          : makeReading("NVME", face.nvmeTempC, face.nvmeLimitC)
        const nvmeR = makeReading("NVME", face.nvmeTempC, face.nvmeLimitC)
        const memR = makeReading("MEM", face.memTempC, face.memLimitC)
        let alarm = null
        if (face.hasGpu && nvmeR.hot) alarm = nvmeR
        else if (memR.hot) alarm = memR

        const vramGb = face.vramUsedMib / 1024.0
        const vramStr = vramGb >= 99.95 ? vramGb.toFixed(0) : vramGb.toFixed(1)
        const wattsParts = [[String(Math.round(face.gpuPowerW)), face.inkColor], ["W", face.accentColor]]
        const vramParts = [[vramStr, face.inkColor], ["G", face.accentColor]]
        const namedParts = function(r) {
          return [[r.name + " ", r.hot ? face.urgentColor : face.accentColor], [Math.round(r.v) + "°", r.hot ? face.urgentColor : face.inkColor]]
        }
        const supportParts = function() {
          if (alarm) return namedParts(alarm)
          if (!face.hasGpu) return namedParts(memR)
          return wattsParts.concat([["  ", face.inkColor]], vramParts)
        }

        if (face.faceKind === "mark") {
          const M = 19
          const outer = walkGrid([[8, 16], [0, 16], [0, 0], [16, 0], [16, 16], [11, 16]])
          const inner = walkGrid([[12, 2], [14, 2], [14, 14], [2, 14], [2, 2], [8, 2]])
          const spokes = [[8, 15, 0], [1, 8, 16], [8, 1, 32]]
          const shade = function(r, idx, len) {
            if (r.hot) return face.urgentColor
            const t = idx / Math.max(1, len - 1)
            return t <= r.f ? litCol(t) : dimCol(t)
          }
          for (let i = 0; i < outer.length; i++)
            fillRect(-162 + outer[i][0] * M, -162 + outer[i][1] * M, M, M, shade(a, i, outer.length))
          for (let i = 0; i < inner.length; i++)
            fillRect(-162 + inner[i][0] * M, -162 + inner[i][1] * M, M, M, shade(b, i, inner.length))
          for (let i = 0; i < spokes.length; i++)
            fillRect(-162 + spokes[i][0] * M, -162 + spokes[i][1] * M, M, M, shade(a, spokes[i][2], outer.length))

          if (a.hot) fillRect(-101, -101, 201, 99, face.urgentColor)
          if (b.hot) fillRect(-101, 1, 201, 99, face.urgentColor)
          drawLabel(a, 0, -93, 26, 0, true)
          drawTemp(a, 0, -64, 76, 0, 0)
          drawLabel(b, 0, 9, 26, 0, true)
          drawTemp(b, 0, 38, 76, 0, 0)

          if (face.hasGpu) drawRow(wattsParts, 0, -212, 36, 0, 0)
          if (alarm) drawRow(namedParts(alarm), 0, 185, 36, 0, 0)
          else if (face.hasGpu) drawRow(vramParts, 0, 185, 36, 0, 0)
        } else if (face.faceKind === "columns") {
          const pairArr = [a, b]
          for (let rightIdx = 0; rightIdx < 2; rightIdx++) {
            const r = pairArr[rightIdx]
            const isRight = rightIdx === 1
            const on = Math.max(1, Math.round(r.f * 14))
            for (let i = 0; i < 14; i++) {
              const t = (i + 0.5) / 14.0
              fillRect(isRight ? 6 : -54, 171 - i * 28, 48, 22, r.hot ? face.urgentColor : (i < on ? litCol(t) : dimCol(t)))
            }
            const x = isRight ? 68 : -68
            const align = isRight ? -1 : 1
            drawLabel(r, x, -84, 28, align, false)
            drawTemp(r, x, -50, 72, align, 6)
            const maxLine = [["MAX ", face.accentColor], [Math.round(r.limit) + "°", face.inkColor]]
            const lines = face.hasGpu
              ? (isRight ? [wattsParts, vramParts] : [namedParts(nvmeR), namedParts(memR)])
              : ((isRight || !alarm) ? [maxLine] : [maxLine, namedParts(alarm)])
            for (let i = 0; i < lines.length; i++) {
              drawRow(lines[i], x, 26 + i * 33, 26, align, 0)
            }
          }
        } else {
          // Default: Block
          const CELL = 16
          for (let yi = 0; yi < 30; yi++) {
            const y = -14.5 + yi
            for (let xi = 0; xi < 30; xi++) {
              const x = -14.5 + xi
              const d = Math.sqrt(x * x + y * y)
              if (Math.abs(y) < 2.0 || d > 13.9) continue
              const angle = 180.0 - Math.atan2(Math.abs(y), x) * 180.0 / Math.PI
              const t = Math.max(0.0, Math.min(1.0, (angle - 10.0) / 160.0))
              const ring = d >= 12.1
              const r = y < 0 ? a : b
              if (r.hot) fillRect((x - 0.5) * CELL, (y - 0.5) * CELL, CELL, CELL, face.urgentColor)
              else if (ring) fillRect((x - 0.5) * CELL, (y - 0.5) * CELL, CELL, CELL, t <= r.f ? litCol(t) : dimCol(t))
            }
          }
          drawLabel(a, 0, -166, 30, 0, true)
          drawTemp(a, 0, -130, 108, 0, 0)
          drawRow(supportParts(), 0, -15, 40, 0, 0)
          drawTemp(b, 0, 51, 108, 0, 0)
          drawLabel(b, 0, 144, 30, 0, true)
        }

        ctx.restore()
      }
    }
  }
}
