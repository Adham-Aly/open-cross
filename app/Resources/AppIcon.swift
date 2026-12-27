// Draws the app icon: an open door with a play symbol in its light.
// Run by tools/bundle/icon.sh, which turns the images into AppIcon.icns.
// Usage: AppIcon <folder.iconset>
import AppKit
import SwiftUI

let sRGB = CGColorSpace(name: CGColorSpace.sRGB)!

func color(_ hex: UInt32, _ alpha: Double = 1) -> CGColor {
    CGColor(
        srgbRed: Double(hex >> 16 & 255) / 255, green: Double(hex >> 8 & 255) / 255,
        blue: Double(hex & 255) / 255, alpha: alpha)
}

let teal = (light: UInt32(0x34D4C0), middle: UInt32(0x0E97A5), deep: UInt32(0x08506B))

typealias Stop = (at: Double, color: CGColor)

func at(_ x: Double, _ y: Double) -> CGPoint { CGPoint(x: x, y: y) }

/// A closed polygon with its own corner radius at every point.
func polygon(_ corners: [(point: CGPoint, radius: Double)]) -> CGPath {
    let path = CGMutablePath()
    let first = corners[0].point
    let last = corners[corners.count - 1].point
    path.move(to: at((first.x + last.x) / 2, (first.y + last.y) / 2))
    for (i, corner) in corners.enumerated() {
        let next = corners[(i + 1) % corners.count].point
        path.addArc(tangent1End: corner.point, tangent2End: next, radius: corner.radius)
    }
    path.closeSubpath()
    return path
}

/// The picture on a canvas of 1024 x 1024 points, y downwards.
struct Artwork {
    let g: CGContext
    /// Pixels per point of the canvas.
    let scale: Double
    /// Transparent border, in points of the canvas.
    let margin: Double

    func draw() {
        // Up to 32 pixels the door is larger, plainer, and has its edges on whole pixels.
        let small = scale * 1024 <= 32
        let left = small ? 384.0 : 424.0
        let right = small ? 704.0 : 716.0
        let top = small ? 256.0 : 268.0
        let bottom = small ? 768.0 : 736.0
        let outer = small ? 256.0 : 276.0  // the edge of the door leaf nearest to the viewer
        let rise = small ? 64.0 : 76.0  // how much taller that edge looks

        // The shape macOS 27 gives icons. It shows any other shape shrunk on a grey plate.
        let frame = CGRect(x: 0, y: 0, width: 1024, height: 1024).insetBy(dx: margin, dy: margin)
        let body = RoundedRectangle(cornerRadius: frame.width * 215 / 824, style: .continuous).path(in: frame).cgPath

        withShadow(color(0x000000, 0.3), x: 0, y: 10, blur: 22) {
            inside(body) {
                linear(
                    [(0, color(teal.light)), (0.5, color(teal.middle)), (1, color(teal.deep))],
                    from: at(512, 100), to: at(512, 924))

                g.setBlendMode(.screen)
                radial(
                    [(0, color(0xFFC060, 0.5)), (0.5, color(0xFFC060, 0.2)), (1, color(0xFFC060, 0))],
                    center: at((left + right) / 2, 520), radius: 400)
                g.setBlendMode(.normal)

                let floorLight = polygon([
                    (at(left, bottom - 2), 0), (at(right, bottom - 2), 0),
                    (at(right + 170, 930), 0), (at(left - 90, 930), 0),
                ])
                inside(floorLight) {
                    linear(
                        [(0, color(0xFFDF96)), (0.45, color(0xF8D488, 0.75)), (1, color(0xBFE6A8, 0.12))],
                        from: at(0, bottom), to: at(0, 924))
                }

                let opening = polygon([
                    (at(left, top), 0), (at(right, top), small ? 32 : 52), (at(right, bottom), 0), (at(left, bottom), 0),
                ])
                inside(opening) {
                    linear([(0, color(0xFFE7A3)), (1, color(0xFFB04F))], from: at(0, top), to: at(0, bottom))
                    radial(
                        [(0, color(0xFFFDF0)), (0.5, color(0xFFF3C8, 0.75)), (1, color(0xFFE7A3, 0))],
                        center: at((left + right) / 2, 440), radius: 330)
                }

                let play =
                    small
                    ? polygon([(at(448, 320), 0), (at(656, 512), 0), (at(448, 704), 0)])
                    : polygon([(at(510, 388), 30), (at(684, 502), 30), (at(510, 616), 30)])
                inside(play) {
                    linear([(0, color(teal.middle)), (1, color(teal.deep))], from: at(0, small ? 200 : 390), to: at(0, 614))
                }

                let leafRadius = small ? 20.0 : 36.0
                let leaf = polygon([
                    (at(left, top), 0), (at(left, bottom), 0),
                    (at(outer, bottom + rise), leafRadius), (at(outer, top - rise), leafRadius),
                ])
                withShadow(color(teal.deep, 0.6), x: -8, y: 14, blur: 40) {
                    inside(leaf) {
                        linear(
                            [(0, color(0xFFFFFF)), (0.55, color(0xF1F5FF)), (1, color(0xB4C4E4))],
                            from: at(outer, 0), to: at(left, 0))
                        linear(
                            [(0, color(teal.middle, 0)), (1, color(teal.middle, 0.18))],
                            from: at(0, 420), to: at(0, bottom + rise))
                    }
                }
                if !small {
                    let handle = CGRect(x: 366, y: 474, width: 24, height: 66)
                    g.addPath(CGPath(roundedRect: handle, cornerWidth: 12, cornerHeight: 12, transform: nil))
                    g.setFillColor(color(teal.middle))
                    g.fillPath()
                    rim(
                        leaf, width: 5, [(0, color(0xFFFFFF)), (1, color(0xFFFFFF, 0.2))],
                        from: at(0, top - rise), to: at(0, bottom + rise))
                }
                rim(
                    body, width: small ? 16 : 6,
                    [
                        (0, color(0xFFFFFF, 0.5)), (0.3, color(0xFFFFFF, 0.12)),
                        (0.75, color(0xFFFFFF, 0.05)), (1, color(0xFFFFFF, 0.3)),
                    ],
                    from: at(420, 100), to: at(600, 924))
            }
        }
    }

    private func inside(_ path: CGPath, _ draw: () -> Void) {
        g.saveGState()
        g.addPath(path)
        g.clip()
        draw()
        g.restoreGState()
    }

    /// Everything drawn throws one common shadow. Shadows ignore the canvas's scale, so it is applied here.
    private func withShadow(_ shadow: CGColor, x: Double, y: Double, blur: Double, _ draw: () -> Void) {
        g.saveGState()
        g.setShadow(offset: CGSize(width: x * scale, height: -y * scale), blur: blur * scale, color: shadow)
        g.beginTransparencyLayer(auxiliaryInfo: nil)
        draw()
        g.endTransparencyLayer()
        g.restoreGState()
    }

    /// Light caught by the inner edge of a shape.
    private func rim(_ path: CGPath, width: Double, _ stops: [Stop], from: CGPoint, to: CGPoint) {
        inside(path) {
            g.addPath(path)
            g.setLineWidth(width * 2)
            g.replacePathWithStrokedPath()
            g.clip()
            g.setBlendMode(.plusLighter)
            linear(stops, from: from, to: to)
        }
    }

    private func linear(_ stops: [Stop], from: CGPoint, to: CGPoint) {
        g.drawLinearGradient(
            gradient(stops), start: from, end: to, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    }

    private func radial(_ stops: [Stop], center: CGPoint, radius: Double) {
        g.drawRadialGradient(
            gradient(stops), startCenter: center, startRadius: 0, endCenter: center, endRadius: radius, options: [])
    }

    private func gradient(_ stops: [Stop]) -> CGGradient {
        CGGradient(colorsSpace: sRGB, colors: stops.map(\.color) as CFArray, locations: stops.map { CGFloat($0.at) })!
    }
}

func image(size: Int, factor: Int) -> Data {
    let pixels = size * factor
    let g = CGContext(
        data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0, space: sRGB,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let scale = Double(pixels) / 1024
    g.translateBy(x: 0, y: Double(pixels))
    g.scaleBy(x: scale, y: -scale)
    // The border macOS uses is 100 of 1024, rounded down to whole pixels of the size before doubling for Retina.
    let margin = Double(size * 100 / 1024) * 1024 / Double(size)
    Artwork(g: g, scale: scale, margin: margin).draw()
    return NSBitmapImageRep(cgImage: g.makeImage()!).representation(using: .png, properties: [:])!
}

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("usage: AppIcon <folder.iconset>\n".utf8))
    exit(64)
}
let folder = URL(filePath: CommandLine.arguments[1], directoryHint: .isDirectory)
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
for size in [16, 32, 128, 256, 512] {
    // macOS 27 puts every 16 and 32 pixel image on a grey plate, whatever its shape.
    // Without them, screens that are not Retina get a clean reduction of a larger image.
    if size > 32 {
        try image(size: size, factor: 1).write(to: folder.appending(path: "icon_\(size)x\(size).png"))
    }
    try image(size: size, factor: 2).write(to: folder.appending(path: "icon_\(size)x\(size)@2x.png"))
}
