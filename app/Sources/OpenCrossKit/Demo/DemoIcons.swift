import AppKit
import SwiftUI

/// Icons for sample programs, drawn here so that no real product's artwork is needed. They are of every kind that Windows icons
/// are: squares filled to the edge, free shapes, tiny ones, and ones on a white ground.
enum DemoIcon: String, CaseIterable, Sendable {
    case lantern, rally, tide, moth, orchard, planet, copper, editor, archive, audio, store, pixel, ledger

    private var pixels: CGFloat {
        switch self {
        case .pixel: 32
        case .ledger: 48
        default: 256
        }
    }

    private static let folder = FileManager.default.temporaryDirectory.appending(component: "demo-icons")

    /// The core hands over icons as files, so the samples do too.
    var file: String { Self.folder.appending(component: "\(rawValue).png").path }
    var data: Data? { try? Data(contentsOf: URL(filePath: file)) }

    /// Draws those that are not there yet. Without it the samples have no icons.
    @MainActor static func prepare() throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        for icon in allCases where !FileManager.default.fileExists(atPath: icon.file) {
            let picture = DemoArtwork(icon: icon).frame(width: 256, height: 256).scaleEffect(icon.pixels / 256)
            let renderer = ImageRenderer(content: picture.frame(width: icon.pixels, height: icon.pixels))
            renderer.scale = 1
            guard let image = renderer.cgImage else { continue }
            try NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])?.write(to: URL(filePath: icon.file), options: .atomic)
        }
    }
}

private func rgb(_ value: UInt32, _ opacity: Double = 1) -> Color {
    Color(.sRGB, red: Double(value >> 16 & 0xFF) / 255, green: Double(value >> 8 & 0xFF) / 255, blue: Double(value & 0xFF) / 255, opacity: opacity)
}

private func fade(_ colours: UInt32...) -> LinearGradient {
    LinearGradient(colors: colours.map { rgb($0) }, startPoint: .top, endPoint: .bottom)
}

/// A shape given by points in a 256 by 256 square, y down.
private struct Poly: Shape {
    let points: [(CGFloat, CGFloat)]
    init(_ points: (CGFloat, CGFloat)...) { self.points = points }
    func path(in rect: CGRect) -> Path {
        Path { p in
            for (i, point) in points.enumerated() {
                let q = CGPoint(x: point.0 / 256 * rect.width, y: point.1 / 256 * rect.height)
                if i == 0 { p.move(to: q) } else { p.addLine(to: q) }
            }
            p.closeSubpath()
        }
    }
}

private struct Curve: Shape {
    let build: @Sendable (inout Path) -> Void
    init(_ build: @escaping @Sendable (inout Path) -> Void) { self.build = build }
    func path(in rect: CGRect) -> Path {
        var p = Path(); build(&p)
        return p.applying(CGAffineTransform(scaleX: rect.width / 256, y: rect.height / 256))
    }
}

private struct Hills: Shape {
    let base: CGFloat, height: CGFloat, waves: CGFloat, shift: CGFloat
    func path(in rect: CGRect) -> Path {
        Path { p in
            p.move(to: CGPoint(x: 0, y: rect.maxY))
            for x in stride(from: 0, through: rect.width, by: 2) {
                p.addLine(to: CGPoint(x: x, y: base + sin(x / rect.width * .pi * 2 * waves + shift) * height))
            }
            p.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY)); p.closeSubpath()
        }
    }
}

private struct DemoArtwork: View {
    let icon: DemoIcon

    var body: some View {
        ZStack {
            switch icon {
            case .lantern: lantern
            case .rally: rally
            case .tide: tide
            case .moth: moth
            case .orchard: orchard
            case .planet: planet
            case .copper: copper
            case .editor: editor
            case .archive: archive
            case .audio: audio
            case .store: store
            case .pixel: pixel
            case .ledger: ledger
            }
        }
        .frame(width: 256, height: 256)
        .environment(\.colorScheme, .light)
    }

    private var lantern: some View {
        ZStack {
            fade(0x1B1147, 0x5B2A7A, 0xE8743B)
            Circle().fill(RadialGradient(colors: [rgb(0xFFE9A8), rgb(0xFFB34D, 0.5), .clear], center: .center, startRadius: 6, endRadius: 110))
                .frame(width: 220).position(x: 128, y: 118)
            // A keep with a lit window.
            Poly((58, 256), (58, 150), (70, 150), (70, 138), (82, 138), (82, 150), (94, 150), (94, 104), (88, 104), (88, 84), (100, 84), (100, 94), (112, 94),
                (112, 84), (144, 84), (144, 94), (156, 94), (156, 84), (168, 84), (168, 104), (162, 104), (162, 150), (174, 150), (174, 138), (186, 138),
                (186, 150), (198, 150), (198, 256)).fill(fade(0x2A1650, 0x0E0826))
            Poly((108, 84), (128, 34), (148, 84)).fill(rgb(0x1A0E3A))
            Capsule().fill(rgb(0xFFD873)).frame(width: 26, height: 46).position(x: 128, y: 138).shadow(color: rgb(0xFFC24A), radius: 16)
            Capsule().fill(rgb(0xFFB95A)).frame(width: 12, height: 22).position(x: 76, y: 184)
            Capsule().fill(rgb(0xFFB95A)).frame(width: 12, height: 22).position(x: 180, y: 184)
            Hills(base: 232, height: 8, waves: 1.2, shift: 1).fill(rgb(0x070316))
        }
    }

    private var rally: some View {
        ZStack {
            fade(0xFF3D54, 0xFF7A3D, 0xFFC857)
            Circle().fill(fade(0xFFF3B8, 0xFFD25A)).frame(width: 128).position(x: 128, y: 110)
            Poly((0, 150), (60, 104), (104, 146), (150, 96), (206, 140), (256, 112), (256, 180), (0, 180)).fill(rgb(0x8E1F4F))
            Rectangle().fill(fade(0x4A1038, 0x23061E)).frame(height: 106).position(x: 128, y: 205)
            Poly((116, 152), (140, 152), (226, 256), (30, 256)).fill(fade(0x5D4257, 0x2E2130))
            Poly((126, 158), (130, 158), (133, 184), (123, 184)).fill(.white)
            Poly((122, 196), (134, 196), (140, 236), (116, 236)).fill(.white)
        }
    }

    private var tide: some View {
        ZStack {
            fade(0x073B5C, 0x0E7C9B, 0x5FE0D0)
            Circle().fill(rgb(0xF4FFF2)).frame(width: 70).position(x: 178, y: 72).shadow(color: rgb(0xD8FFF4), radius: 26)
            Hills(base: 146, height: 16, waves: 1.3, shift: 0.4).fill(fade(0x3FC7C5, 0x1593A8))
            Hills(base: 176, height: 18, waves: 1.1, shift: 2.4).fill(fade(0x1A9DB4, 0x0B5F86))
            Hills(base: 212, height: 14, waves: 1.4, shift: 4.4).fill(fade(0x0C5E88, 0x062D50))
            Poly((92, 60), (92, 156), (40, 156)).fill(rgb(0xFFF6DF))
            Poly((98, 76), (98, 156), (138, 156)).fill(rgb(0xFF8A5C))
            Poly((34, 164), (148, 164), (128, 192), (54, 192)).fill(rgb(0x4B2230))
        }
    }

    private var moth: some View {
        ZStack {
            fade(0x1C2350, 0x3E3C8F, 0x7A5CC8)
            Circle().fill(rgb(0xF3E9FF)).frame(width: 150).position(x: 128, y: 116)
            ForEach([1.0, -1.0], id: \.self) { side in
                Curve { p in
                    p.move(to: CGPoint(x: 128, y: 112))
                    p.addCurve(to: CGPoint(x: 226, y: 84), control1: CGPoint(x: 150, y: 60), control2: CGPoint(x: 210, y: 50))
                    p.addCurve(to: CGPoint(x: 128, y: 160), control1: CGPoint(x: 236, y: 140), control2: CGPoint(x: 170, y: 160))
                    p.addCurve(to: CGPoint(x: 176, y: 204), control1: CGPoint(x: 176, y: 150), control2: CGPoint(x: 200, y: 180))
                    p.addCurve(to: CGPoint(x: 128, y: 160), control1: CGPoint(x: 156, y: 220), control2: CGPoint(x: 134, y: 190))
                }
                .fill(fade(0x2B2466, 0x15103A)).scaleEffect(x: side, y: 1)
                Circle().fill(rgb(0xFFC66E)).frame(width: 18).position(x: 128 + 58 * side, y: 104)
            }
            Capsule().fill(rgb(0x0F0B2C)).frame(width: 16, height: 86).position(x: 128, y: 142)
        }
    }

    private var orchard: some View {
        ZStack {
            Curve { p in
                p.move(to: CGPoint(x: 128, y: 82))
                p.addCurve(to: CGPoint(x: 226, y: 138), control1: CGPoint(x: 160, y: 50), control2: CGPoint(x: 226, y: 68))
                p.addCurve(to: CGPoint(x: 128, y: 236), control1: CGPoint(x: 226, y: 200), control2: CGPoint(x: 176, y: 256))
                p.addCurve(to: CGPoint(x: 30, y: 138), control1: CGPoint(x: 80, y: 256), control2: CGPoint(x: 30, y: 200))
                p.addCurve(to: CGPoint(x: 128, y: 82), control1: CGPoint(x: 30, y: 68), control2: CGPoint(x: 96, y: 50))
            }
            .fill(RadialGradient(colors: [rgb(0xFF8D6B), rgb(0xE02D3C), rgb(0x8C0F2A)], center: UnitPoint(x: 0.35, y: 0.4), startRadius: 4, endRadius: 150))
            Curve { p in
                p.move(to: CGPoint(x: 126, y: 88)); p.addQuadCurve(to: CGPoint(x: 142, y: 28), control: CGPoint(x: 122, y: 54))
            }.stroke(rgb(0x6B3B1E), style: StrokeStyle(lineWidth: 11, lineCap: .round))
            Curve { p in
                p.move(to: CGPoint(x: 136, y: 56)); p.addQuadCurve(to: CGPoint(x: 212, y: 34), control: CGPoint(x: 170, y: 10))
                p.addQuadCurve(to: CGPoint(x: 136, y: 56), control: CGPoint(x: 180, y: 72))
            }.fill(fade(0x9BE06A, 0x3C9A3C))
            Ellipse().fill(.white.opacity(0.55)).frame(width: 34, height: 54).rotationEffect(.degrees(28)).position(x: 74, y: 128)
            Circle().fill(rgb(0x3A0716)).frame(width: 50).position(x: 158, y: 172)
            Circle().fill(rgb(0xFFD66B)).frame(width: 16).position(x: 150, y: 168)
            Circle().fill(rgb(0xFFD66B)).frame(width: 16).position(x: 170, y: 168)
        }
    }

    private var planet: some View {
        ZStack {
            Ellipse().stroke(fade(0xFFE3A3, 0xE79B4A), lineWidth: 18).frame(width: 236, height: 78).rotationEffect(.degrees(-20))
            Circle().fill(RadialGradient(colors: [rgb(0xBFA2FF), rgb(0x7A4BE0), rgb(0x34167F)], center: UnitPoint(x: 0.32, y: 0.28), startRadius: 4, endRadius: 140)).frame(width: 164)
            Ellipse().trim(from: 0.02, to: 0.48).stroke(fade(0xFFF0C4, 0xF0AC57), style: StrokeStyle(lineWidth: 18)).frame(width: 236, height: 78).rotationEffect(.degrees(-20))
        }
    }

    private var copper: some View {
        ZStack {
            ForEach(0..<10) { i in
                RoundedRectangle(cornerRadius: 8).fill(rgb(0x8C4A22)).frame(width: 40, height: 246).rotationEffect(.degrees(Double(i) * 18))
            }
            Circle().fill(LinearGradient(colors: [rgb(0xFFD2A0), rgb(0xD27C3F), rgb(0x7A3A18)], startPoint: .topLeading, endPoint: .bottomTrailing)).frame(width: 204)
            Circle().fill(LinearGradient(colors: [rgb(0x6E3214), rgb(0xE9A266)], startPoint: .topLeading, endPoint: .bottomTrailing)).frame(width: 152)
            Circle().fill(fade(0x20262E, 0x3D4B5A)).frame(width: 132)
            Circle().fill(rgb(0xFFE9C9)).frame(width: 84)
            Circle().fill(fade(0x252C35, 0x37434F)).frame(width: 78).offset(x: 24, y: -10)
        }
    }

    private var editor: some View {
        ZStack {
            Curve { p in
                p.move(to: CGPoint(x: 52, y: 10)); p.addLine(to: CGPoint(x: 154, y: 10)); p.addLine(to: CGPoint(x: 206, y: 62))
                p.addLine(to: CGPoint(x: 206, y: 246)); p.addLine(to: CGPoint(x: 52, y: 246)); p.closeSubpath()
            }.fill(fade(0xFFFFFF, 0xE6EEF4)).shadow(color: .black.opacity(0.3), radius: 6, y: 3)
            Poly((154, 10), (154, 62), (206, 62)).fill(rgb(0xB9CBD8))
            ForEach(0..<6) { i in
                Capsule().fill(rgb([0x35A46B, 0x8FA3B2, 0x3E8FE0, 0x8FA3B2, 0x8FA3B2, 0x35A46B][i])).frame(width: [60, 104, 82, 96, 70, 48][i], height: 10)
                    .position(x: 74 + [60, 104, 82, 96, 70, 48][i] / 2, y: 90 + CGFloat(i) * 22)
            }
            Poly((226, 92), (248, 114), (150, 212), (120, 220), (128, 190)).fill(LinearGradient(colors: [rgb(0x7CE08A), rgb(0x1E9A56)], startPoint: .topLeading, endPoint: .bottomTrailing))
            Poly((226, 92), (248, 114), (236, 126), (214, 104)).fill(rgb(0xFF7E79))
            Poly((128, 190), (150, 212), (120, 220)).fill(rgb(0xF9DDB0))
        }
    }

    private var archive: some View {
        ZStack {
            Poly((20, 78), (128, 24), (236, 78), (128, 132)).fill(fade(0xF7CF8D, 0xE6AC5B))
            Poly((20, 78), (128, 132), (128, 244), (20, 190)).fill(fade(0xD6923F, 0xB06F25))
            Poly((236, 78), (128, 132), (128, 244), (236, 190)).fill(fade(0xBD7B2F, 0x8C5317))
            Poly((58, 59), (166, 113), (166, 146), (190, 134), (190, 101), (82, 47)).fill(fade(0x5AA9F5, 0x2468C9))
            Poly((166, 113), (190, 101), (190, 146), (166, 158)).fill(rgb(0x1D54A6))
        }
    }

    private var audio: some View {
        ZStack {
            Circle().trim(from: 0.5, to: 1).stroke(fade(0x505A78, 0x2A3148), style: StrokeStyle(lineWidth: 26, lineCap: .round)).frame(width: 196).position(x: 128, y: 134)
            ForEach([32.0, 224], id: \.self) { x in
                RoundedRectangle(cornerRadius: 22).fill(fade(0xFF9A4D, 0xE2491E)).frame(width: 54, height: 98).position(x: x, y: 174)
            }
            ForEach(0..<7) { i in
                Capsule().fill(fade(0xFFD36E, 0xFF6A3C)).frame(width: 10, height: [28, 66, 44, 98, 52, 76, 30][i]).position(x: 74 + CGFloat(i) * 18, y: 160)
            }
        }
    }

    private var store: some View {
        ZStack {
            Circle().fill(fade(0x2D5D92, 0x102A4C, 0x0B1B33)).padding(4)
            Curve { p in
                p.move(to: CGPoint(x: 84, y: 92))
                p.addCurve(to: CGPoint(x: 172, y: 92), control1: CGPoint(x: 108, y: 82), control2: CGPoint(x: 148, y: 82))
                p.addCurve(to: CGPoint(x: 214, y: 168), control1: CGPoint(x: 198, y: 94), control2: CGPoint(x: 212, y: 134))
                p.addCurve(to: CGPoint(x: 164, y: 158), control1: CGPoint(x: 212, y: 200), control2: CGPoint(x: 182, y: 180))
                p.addLine(to: CGPoint(x: 92, y: 158))
                p.addCurve(to: CGPoint(x: 42, y: 168), control1: CGPoint(x: 74, y: 180), control2: CGPoint(x: 44, y: 200))
                p.addCurve(to: CGPoint(x: 84, y: 92), control1: CGPoint(x: 44, y: 134), control2: CGPoint(x: 58, y: 94))
            }.fill(fade(0xFFFFFF, 0xC9DCF0))
            RoundedRectangle(cornerRadius: 3).fill(rgb(0x1B3F69)).frame(width: 34, height: 11).position(x: 92, y: 124)
            RoundedRectangle(cornerRadius: 3).fill(rgb(0x1B3F69)).frame(width: 11, height: 34).position(x: 92, y: 124)
            Circle().fill(rgb(0x4FC3F7)).frame(width: 16).position(x: 166, y: 112)
            Circle().fill(rgb(0x1B3F69)).frame(width: 16).position(x: 180, y: 130)
        }
    }

    /// A 32 pixel icon of the kind old programs have.
    private var pixel: some View {
        Canvas { context, _ in
            let rows = [
                "................", "....kkkkkk......", "..kkwwwwwwkk....", ".kwwwrrwwwwwk...", ".kwwwrrwwbbwwk..", "kwyywwwwwbbwwwk.", "kwyywwwwwwwwwwk.", "kwwwwwwwwwggwwk.",
                "kwwppwwwwwggwk..", "kwwppwwwkkkkk...", ".kwwwwwk....oo..", "..kwwwwwk..oo...", "...kkwwwwkoo....", ".....kkkkoo.....", "........oo......", "................",
            ]
            let colours: [Character: UInt32] = ["k": 0x3A2A1E, "w": 0xE8B878, "r": 0xE03030, "b": 0x2060E0, "y": 0xF8E040, "g": 0x30A040, "p": 0x9040C0, "o": 0x5070A0]
            for (y, row) in rows.enumerated() {
                for (x, cell) in row.enumerated() {
                    if let colour = colours[cell] { context.fill(Path(CGRect(x: x * 16, y: y * 16, width: 16, height: 16)), with: .color(rgb(colour))) }
                }
            }
        }
    }

    /// Opaque white background, 48 pixels.
    private var ledger: some View {
        ZStack {
            Color.white
            HStack(alignment: .bottom, spacing: 14) {
                ForEach(0..<4) { i in Rectangle().fill(rgb([0x2F80ED, 0x27AE60, 0xF2994A, 0xEB5757][i])).frame(width: 34, height: [70, 120, 96, 168][i]) }
            }
        }
    }
}
