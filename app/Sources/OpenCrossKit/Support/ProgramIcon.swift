import ImageIO
import SwiftUI

/// The icon of a program, job or offer, made to look intended whatever kind of icon file it came from.
struct ProgramIcon: View {
    enum Source: Equatable {
        case file(String?)
        case data(Data?)
    }

    let source: Source
    let size: CGFloat

    var body: some View {
        WithIcon(source: source, size: size) { icon in IconPicture(icon: icon, size: size) }
    }
}

/// Loads an icon and hands it to its content: nil for the moment it takes to read the file.
struct WithIcon<Content: View>: View {
    let source: ProgramIcon.Source
    let size: CGFloat
    @ViewBuilder let content: (Icon?) -> Content

    @Environment(\.displayScale) private var scale
    @State private var loaded: (picture: IconLoader.Picture, icon: Icon)?

    var body: some View {
        // The details show the icon of a card a little smaller. The same picture serves both, so nothing flashes there.
        let picture = IconLoader.Picture(source, pixels: Int((size > 64 ? CardShape.icon : size) * scale))
        content(icon(of: picture)).task(id: picture) {
            guard let picture, loaded?.picture != picture else { return }
            loaded = (picture, await IconLoader.load(picture))
        }
    }

    private func icon(of picture: IconLoader.Picture?) -> Icon? {
        guard let picture else { return .missing }
        // The one before stays for a moment when an installation has become its program.
        return loaded?.picture == picture ? loaded?.icon : IconLoader.known(picture) ?? loaded?.icon
    }
}

/// A picture together with what a card needs to know of it.
struct Icon: Sendable {
    let image: CGImage?
    /// The width of the picture in the file.
    let pixels: Int
    /// Up to its corners, as old icons on a white ground are.
    let isOpaque: Bool
    let palette: Palette

    static let missing = Icon(image: nil, pixels: 0, isOpaque: false, palette: .neutral)
}

struct IconPicture: View {
    @Environment(\.displayScale) private var scale
    /// Nil while it is being read. A symbol would only flash.
    let icon: Icon?
    let size: CGFloat
    /// Decides what stands there without a picture.
    var isGame = false

    var body: some View {
        content.frame(width: size, height: size).accessibilityHidden(true)
    }

    @ViewBuilder private var content: some View {
        if let icon {
            if let image = icon.image {
                let picture = Image(decorative: image, scale: scale).resizable().interpolation(.high).scaledToFit()
                // Never blown up: a small one stands on a plate, as small as it is meant to be.
                if icon.pixels < 96, CGFloat(icon.pixels) < size * scale * 0.75 {
                    plate { picture.frame(width: size * 0.46).clipShape(.rect(cornerRadius: size * 0.05)) }
                } else if icon.isOpaque {
                    picture.clipShape(.rect(cornerRadius: size * 0.225, style: .continuous)).padding(size * 0.03)
                } else {
                    picture
                }
            } else {
                plate {
                    Image(systemName: isGame ? "gamecontroller" : "macwindow").resizable().scaledToFit().fontWeight(.light)
                        .frame(width: size * 0.42).foregroundStyle(.secondary)
                }
            }
        } else {
            Color.clear
        }
    }

    private func plate(@ViewBuilder _ content: () -> some View) -> some View {
        Plate(cornerRadius: size * 0.215).overlay(content: content).padding(size * 0.04)
    }
}

/// The base of an icon that is too small to stand alone, or missing.
private struct Plate: View {
    @Environment(\.colorScheme) private var scheme
    let cornerRadius: CGFloat

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        let isDark = scheme == .dark
        shape
            .fill(LinearGradient(
                colors: isDark ? [.white.opacity(0.22), .white.opacity(0.12)] : [.white, .white.opacity(0.78)], startPoint: .top, endPoint: .bottom))
            .overlay { shape.strokeBorder(isDark ? .white.opacity(0.14) : .black.opacity(0.06), lineWidth: 1) }
    }
}

/// Reads and scales pictures in the background and remembers those that came from files.
@MainActor enum IconLoader {
    /// What to draw, exactly: an update can put another icon at the same path.
    struct Picture: Equatable {
        fileprivate enum Origin: Equatable {
            case file(String, seconds: Int, nanoseconds: Int)
            case data(Data)
        }

        fileprivate let origin: Origin
        fileprivate let pixels: Int

        /// Nil when there is no picture.
        init?(_ source: ProgramIcon.Source, pixels: Int) {
            switch source {
            case .file(let path):
                var about = stat()
                guard let path, stat(path, &about) == 0 else { return nil }
                origin = .file(path, seconds: about.st_mtimespec.tv_sec, nanoseconds: about.st_mtimespec.tv_nsec)
            case .data(let data):
                guard let data else { return nil }
                origin = .data(data)
            }
            self.pixels = pixels
        }

        fileprivate var key: NSString? {
            guard case .file(let path, let seconds, let nanoseconds) = origin else { return nil }
            return "\(pixels) \(seconds).\(nanoseconds) \(path)" as NSString
        }
    }

    private final class Entry {
        let icon: Icon
        init(_ icon: Icon) { self.icon = icon }
    }

    private static let icons: NSCache<NSString, Entry> = {
        let icons = NSCache<NSString, Entry>()
        icons.countLimit = 500
        return icons
    }()
    /// Pictures being read. A drawing off screen waits for them.
    private(set) static var pending = 0

    static func known(_ picture: Picture) -> Icon? { picture.key.flatMap(icons.object)?.icon }

    static func load(_ picture: Picture) async -> Icon {
        if let known = known(picture) { return known }
        pending += 1
        defer { pending -= 1 }
        let icon = await decode(picture)
        if icon.image != nil, let key = picture.key { icons.setObject(Entry(icon), forKey: key) }
        return icon
    }

    @concurrent private static func decode(_ picture: Picture) async -> Icon {
        let source =
            switch picture.origin {
            case .file(let path, _, _): CGImageSourceCreateWithURL(URL(filePath: path) as CFURL, nil)
            case .data(let data): CGImageSourceCreateWithData(data as CFData, nil)
            }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: picture.pixels,
            // Otherwise the main thread unpacks it when it is drawn first.
            kCGImageSourceShouldCacheImmediately: true,
        ]
        guard let source, let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else { return .missing }
        let about = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any]
        let small = smallCopy(of: image)
        return Icon(
            image: image, pixels: about?[kCGImagePropertyPixelWidth] as? Int ?? image.width,
            isOpaque: [0, side - 1, side * (side - 1), side * side - 1].allSatisfy { small[$0 * 4 + 3] > 250 }, palette: Palette(pixels: small))
    }

    /// Quick to look through, and already mixes what the eye mixes.
    nonisolated private static let side = 24

    /// Premultiplied RGBA.
    nonisolated private static func smallCopy(of image: CGImage) -> [UInt8] {
        var bytes = [UInt8](repeating: 0, count: side * side * 4)
        let context = CGColorSpace(name: CGColorSpace.sRGB).flatMap {
            CGContext(
                data: &bytes, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4, space: $0,
                bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        }
        context?.interpolationQuality = .medium
        context?.draw(image, in: CGRect(x: 0, y: 0, width: side, height: side))
        return bytes
    }
}
