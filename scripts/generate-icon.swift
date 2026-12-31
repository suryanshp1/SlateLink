#!/usr/bin/env swift
import AppKit
import CoreGraphics
import Foundation

// Renders SlateLink's canonical dual-display icon from one shared drawing routine:
// 1. macOS AppIcon.iconset (16..1024 px) following the macOS HIG icon grid
//    (824x824 squircle centered inside a 1024x1024 canvas with drop shadow).
// 2. Optional web/PWA PNGs via `--web-dir <dir>` (full-bleed, no outer padding):
//    - icon-192.png (192x192 rounded squircle)
//    - icon-512.png (512x512 rounded squircle)
//    - apple-touch-icon.png (180x180 square for iOS mask)

let fm = FileManager.default
let args = CommandLine.arguments
guard args.count >= 2 else {
    fputs("Usage: swift scripts/generate-icon.swift <output.iconset> [preview.png] [--web-dir <web-client>]\n", stderr)
    exit(1)
}

var positional: [String] = []
var webDir: String?
var idx = 1
while idx < args.count {
    if args[idx] == "--web-dir", idx + 1 < args.count {
        webDir = args[idx + 1]
        idx += 2
    } else {
        positional.append(args[idx])
        idx += 1
    }
}

guard let iconsetPath = positional.first else {
    fputs("Missing <output.iconset> argument\n", stderr)
    exit(1)
}

let iconsetURL = URL(fileURLWithPath: iconsetPath, isDirectory: true)
try? fm.removeItem(at: iconsetURL)
try fm.createDirectory(at: iconsetURL, withIntermediateDirectories: true)

func srgb(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1.0) -> CGColor {
    CGColor(
        colorSpace: CGColorSpace(name: CGColorSpace.sRGB)!,
        components: [r / 255.0, g / 255.0, b / 255.0, a]
    )!
}

func renderIcon(pixelSize: Int, fullBleed: Bool = false, rounded: Bool = true) -> Data? {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: pixelSize,
        pixelsHigh: pixelSize,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .calibratedRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    )!
    rep.size = NSSize(width: pixelSize, height: pixelSize)

    guard let nsCtx = NSGraphicsContext(bitmapImageRep: rep) else { return nil }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = nsCtx
    let ctx = nsCtx.cgContext
    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)

    let s = CGFloat(pixelSize)
    let scale = s / 1024.0
    ctx.clear(CGRect(x: 0, y: 0, width: s, height: s))

    // macOS HIG icon grid: 824x824 body inside 1024x1024 canvas.
    // Web/PWA variants use full-bleed geometry so favicons and home-screen icons stay crisp.
    let tileSize = fullBleed ? s : 824.0 * scale
    let tileOrigin = fullBleed ? 0.0 : 100.0 * scale
    let tileRect = CGRect(x: tileOrigin, y: tileOrigin, width: tileSize, height: tileSize)
    let cornerRadius = rounded ? (tileSize * 0.225) : 0.0
    let tilePath = rounded
        ? CGPath(roundedRect: tileRect, cornerWidth: cornerRadius, cornerHeight: cornerRadius, transform: nil)
        : CGPath(rect: tileRect, transform: nil)

    // Soft outer drop shadow on macOS iconset sizes >= 64px
    if !fullBleed && pixelSize >= 64 {
        ctx.saveGState()
        ctx.setShadow(
            offset: CGSize(width: 0, height: -12.0 * scale),
            blur: 24.0 * scale,
            color: srgb(0, 0, 0, 0.40)
        )
        ctx.addPath(tilePath)
        ctx.setFillColor(srgb(20, 23, 26, 1.0))
        ctx.fillPath()
        ctx.restoreGState()
    }

    // Clip to squircle for fills and accents
    ctx.saveGState()
    ctx.addPath(tilePath)
    ctx.clip()

    // Base slate vertical gradient (#262D36 -> #14171A -> #0F1215)
    let cs = CGColorSpace(name: CGColorSpace.sRGB)!
    let bgGrad = CGGradient(
        colorsSpace: cs,
        colors: [
            srgb(38, 45, 54),
            srgb(20, 23, 26),
            srgb(14, 17, 20),
        ] as CFArray,
        locations: [0.0, 0.55, 1.0]
    )!
    ctx.drawLinearGradient(
        bgGrad,
        start: CGPoint(x: s / 2.0, y: tileRect.maxY),
        end: CGPoint(x: s / 2.0, y: tileRect.minY),
        options: []
    )

    // Subtle cool blue radial glow behind the linked secondary display
    let glowCenter = CGPoint(x: tileOrigin + tileSize * (40.0 / 64.0), y: tileOrigin + tileSize * (26.0 / 64.0))
    let glowGrad = CGGradient(
        colorsSpace: cs,
        colors: [
            srgb(106, 160, 245, 0.24),
            srgb(106, 160, 245, 0.06),
            srgb(106, 160, 245, 0.0),
        ] as CFArray,
        locations: [0.0, 0.45, 1.0]
    )!
    ctx.drawRadialGradient(
        glowGrad,
        startCenter: glowCenter,
        startRadius: 0,
        endCenter: glowCenter,
        endRadius: tileSize * (340.0 / 824.0),
        options: [.drawsAfterEndLocation]
    )

    // Helper: map web-client/icon.svg 64x64 coordinates into the 824x824 tile
    // (slightly inset for generous visual balance inside the squircle).
    let glyphScale = (tileSize / 64.0) * 1.0
    func svgRect(x: CGFloat, y: CGFloat, w: CGFloat, h: CGFloat) -> CGRect {
        let cgX = tileOrigin + x * glyphScale
        let cgY = tileOrigin + (64.0 - y - h) * glyphScale
        return CGRect(x: cgX, y: cgY, width: w * glyphScale, height: h * glyphScale)
    }

    // Slight stroke bump at tiny sizes (16px, 32px) so lines stay distinct
    let strokeWidth: CGFloat = (pixelSize <= 32 ? 3.5 : 2.65) * glyphScale
    let displayRadius: CGFloat = 4.0 * glyphScale

    // Primary Mac display (slightly nudged up-left for optical centering)
    let primaryRect = svgRect(x: 11.0, y: 15.0, w: 30.5, h: 21.5)
    let primaryPath = CGPath(roundedRect: primaryRect, cornerWidth: displayRadius, cornerHeight: displayRadius, transform: nil)
    ctx.addPath(primaryPath)
    ctx.setFillColor(srgb(255, 255, 255, 0.08))
    ctx.fillPath()

    ctx.addPath(primaryPath)
    ctx.setStrokeColor(srgb(245, 248, 252, 0.96))
    ctx.setLineWidth(strokeWidth)
    ctx.setLineJoin(.round)
    ctx.strokePath()

    // Stand bar: clean gap below primary display and clear of the tablet frame
    ctx.beginPath()
    let standY = tileOrigin + (64.0 - 43.0) * glyphScale
    ctx.move(to: CGPoint(x: tileOrigin + 19.0 * glyphScale, y: standY))
    ctx.addLine(to: CGPoint(x: tileOrigin + 25.0 * glyphScale, y: standY))
    ctx.setStrokeColor(srgb(245, 248, 252, 0.92))
    ctx.setLineWidth(strokeWidth)
    ctx.setLineCap(.round)
    ctx.strokePath()

    // Secondary linked display: foreground tablet overlapping bottom-right corner
    let secondaryRect = svgRect(x: 28.5, y: 27.5, w: 24.5, h: 19.5)
    let secondaryPath = CGPath(roundedRect: secondaryRect, cornerWidth: displayRadius, cornerHeight: displayRadius, transform: nil)

    // Subtle lift shadow separating secondary tablet from primary display
    if pixelSize >= 64 {
        ctx.saveGState()
        ctx.setShadow(
            offset: CGSize(width: -4.0 * scale, height: -8.0 * scale),
            blur: 18.0 * scale,
            color: srgb(0, 0, 0, 0.55)
        )
        ctx.addPath(secondaryPath)
        ctx.setFillColor(srgb(19, 24, 32, 1.0))
        ctx.fillPath()
        ctx.restoreGState()
    }

    ctx.saveGState()
    ctx.addPath(secondaryPath)
    ctx.clip()
    let secGrad = CGGradient(
        colorsSpace: cs,
        colors: [
            srgb(30, 46, 72),
            srgb(17, 22, 29),
        ] as CFArray,
        locations: [0.0, 1.0]
    )!
    ctx.drawLinearGradient(
        secGrad,
        start: CGPoint(x: secondaryRect.midX, y: secondaryRect.maxY),
        end: CGPoint(x: secondaryRect.midX, y: secondaryRect.minY),
        options: []
    )
    ctx.restoreGState()

    ctx.addPath(secondaryPath)
    ctx.setStrokeColor(srgb(106, 160, 245, 1.0))
    ctx.setLineWidth(strokeWidth)
    ctx.setLineJoin(.round)
    ctx.strokePath()

    // Tiny status pill/dot inside the linked display
    if pixelSize >= 32 {
        let dotR: CGFloat = 1.4 * glyphScale
        let dotCenter = CGPoint(
            x: secondaryRect.midX,
            y: secondaryRect.minY + secondaryRect.height * 0.24
        )
        let dotRect = CGRect(x: dotCenter.x - dotR, y: dotCenter.y - dotR, width: dotR * 2, height: dotR * 2)
        ctx.setFillColor(srgb(106, 160, 245, 0.78))
        ctx.fillEllipse(in: dotRect)
    }

    // Subtle inner rim highlight along the squircle edge
    ctx.addPath(tilePath)
    ctx.setStrokeColor(srgb(255, 255, 255, 0.14))
    ctx.setLineWidth(max(1.0, tileSize * (3.0 / 824.0)))
    ctx.strokePath()

    ctx.restoreGState()
    NSGraphicsContext.restoreGraphicsState()

    return rep.representation(using: .png, properties: [:])
}

let entries: [(String, Int)] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]

var cached: [Int: Data] = [:]
for (name, size) in entries {
    let data = cached[size] ?? renderIcon(pixelSize: size)!
    cached[size] = data
    let url = iconsetURL.appendingPathComponent(name)
    try data.write(to: url)
}

if positional.count >= 2, let preview = cached[512] {
    let previewURL = URL(fileURLWithPath: positional[1])
    try fm.createDirectory(at: previewURL.deletingLastPathComponent(), withIntermediateDirectories: true)
    try preview.write(to: previewURL)
}

print("Generated \(entries.count) icon PNGs in \(iconsetURL.path)")

if let webDir {
    let webURL = URL(fileURLWithPath: webDir, isDirectory: true)
    try fm.createDirectory(at: webURL, withIntermediateDirectories: true)
    let webOutputs: [(String, Int, Bool)] = [
        ("icon-192.png", 192, true),
        ("icon-512.png", 512, true),
        ("apple-touch-icon.png", 180, false),
    ]
    for (filename, size, rounded) in webOutputs {
        guard let data = renderIcon(pixelSize: size, fullBleed: true, rounded: rounded) else {
            fputs("Failed to render \(filename)\n", stderr)
            exit(1)
        }
        try data.write(to: webURL.appendingPathComponent(filename))
    }
    print("Generated \(webOutputs.count) web icon PNGs in \(webURL.path)")
}
