// Draws the icon of a program that has none of its own: a plain window.
// Run by icon/draw.sh, which turns the images into program.icns.
// Usage: draw <folder.iconset>
import AppKit
import SwiftUI

let sRGB = CGColorSpace(name: CGColorSpace.sRGB)!

func grey(_ white: Double, _ alpha: Double = 1) -> CGColor {
    CGColor(colorSpace: sRGB, components: [white * 0.97, white * 0.985, white, alpha])!
}

func box(_ x: Double, _ y: Double, _ width: Double, _ height: Double, radius: Double) -> CGPath {
    RoundedRectangle(cornerRadius: radius, style: .continuous).path(in: CGRect(x: x, y: y, width: width, height: height)).cgPath
}

/// Fills a shape from top to bottom, on a canvas of 1024 x 1024 points, y downwards.
func fill(_ g: CGContext, _ shape: CGPath, _ top: CGColor, _ bottom: CGColor) {
    let bounds = shape.boundingBox
    g.saveGState()
    g.addPath(shape)
    g.clip()
    g.drawLinearGradient(
        CGGradient(colorsSpace: sRGB, colors: [top, bottom] as CFArray, locations: nil)!,
        start: CGPoint(x: 0, y: bounds.minY), end: CGPoint(x: 0, y: bounds.maxY), options: [])
    g.restoreGState()
}

func draw(_ g: CGContext, pixels: Int) {
    let scale = Double(pixels) / 1024
    g.scaleBy(x: scale, y: -scale)
    g.translateBy(x: 0, y: -1024)

    // The shape macOS gives icons.
    let body = box(100, 100, 824, 824, radius: 215)
    g.saveGState()
    g.setShadow(offset: CGSize(width: 0, height: -10 * scale), blur: 22 * scale, color: grey(0, 0.3))
    g.addPath(body)
    g.setFillColor(grey(0.6))
    g.fillPath()
    g.restoreGState()
    fill(g, body, grey(0.66), grey(0.42))

    let window = box(256, 288, 512, 448, radius: 56)
    g.saveGState()
    g.setShadow(offset: CGSize(width: 0, height: -14 * scale), blur: 36 * scale, color: grey(0, 0.28))
    g.addPath(window)
    g.setFillColor(grey(1))
    g.fillPath()
    g.restoreGState()
    g.saveGState()
    g.addPath(window)
    g.clip()
    fill(g, CGPath(rect: CGRect(x: 256, y: 288, width: 512, height: 128), transform: nil), grey(0.34), grey(0.27))
    for x in [314.0, 376, 438] {
        g.setFillColor(grey(0.8))
        g.fillEllipse(in: CGRect(x: x, y: 334, width: 36, height: 36))
    }
    for (y, width) in [(484.0, 384.0), (552, 384), (620, 240)] {
        g.addPath(box(320, y, width, 32, radius: 16))
        g.setFillColor(grey(0.84))
        g.fillPath()
    }
    g.restoreGState()
}

let folder = URL(fileURLWithPath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
// macOS does not recognise its shape in images of 16 and 32 pixels and puts them on a grey plate once more.
for size in [128, 256, 512] {
    for factor in [1, 2] {
        let pixels = size * factor
        let g = CGContext(
            data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0, space: sRGB,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        draw(g, pixels: pixels)
        let image = NSBitmapImageRep(cgImage: g.makeImage()!)
        let name = "icon_\(size)x\(size)\(factor == 2 ? "@2x" : "").png"
        try image.representation(using: .png, properties: [:])!.write(to: folder.appendingPathComponent(name))
    }
}
