import Foundation
import SwiftUI

/// The two hues an icon is remembered by. Only hue and strength come from the icon; lightness is ours, so text on it always reads.
struct Palette: Equatable, Sendable {
    struct Tone: Equatable, Sendable {
        var hue: Double
        var chroma: Double
    }

    let first: Tone
    let second: Tone

    static let neutral = Palette(first: Tone(hue: 265, chroma: 0.012), second: Tone(hue: 265, chroma: 0.012))

    /// Stronger colours are clipped, so that no card shouts.
    private static let strongest = 0.16

    init(first: Tone, second: Tone) {
        self.first = first
        self.second = second
    }

    /// `pixels` are premultiplied RGBA.
    init(pixels: [UInt8]) {
        /// Ten degrees of hue each.
        let bins = 36
        var weight = [Double](repeating: 0, count: bins)
        var chroma = [Double](repeating: 0, count: bins)
        var opaque = 0.0
        for i in stride(from: 0, to: pixels.count, by: 4) where pixels[i + 3] > 40 {
            let alpha = Double(pixels[i + 3])
            let colour = OKLCH(red: Double(pixels[i]) / alpha, green: Double(pixels[i + 1]) / alpha, blue: Double(pixels[i + 2]) / alpha)
            opaque += alpha / 255
            guard colour.chroma > 0.03 else { continue }
            // Vivid colours are what one remembers; near black and near white hardly count.
            let share = alpha / 255 * colour.chroma * (0.3 + min(colour.lightness, 0.75))
            let bin = Int(colour.hue / 10) % bins
            weight[bin] += share
            chroma[bin] += share * colour.chroma
        }
        func around(_ bin: Int) -> Double { weight[(bin + bins - 1) % bins] * 0.6 + weight[bin] + weight[(bin + 1) % bins] * 0.6 }
        func tone(_ bin: Int) -> Tone { Tone(hue: Double(bin) * 10 + 5, chroma: chroma[bin] / weight[bin]) }
        let hues = (0..<bins).filter { weight[$0] > 0 }
        guard let best = hues.max(by: { around($0) < around($1) }), weight.reduce(0, +) / opaque > 0.012 else {
            self = .neutral
            return
        }
        first = tone(best)
        let others = hues.filter { min(($0 - best + bins) % bins, (best - $0 + bins) % bins) >= 4 && around($0) > around(best) * 0.22 }
        if let other = others.max(by: { around($0) < around($1) }) {
            second = tone(other)
        } else {
            // Yellow turns to olive when it gets darker, so warm colours lean towards red.
            second = Tone(hue: first.hue + ((40..<135).contains(first.hue) ? -28 : 28), chroma: first.chroma)
        }
    }

    /// Weak colours stay weak: a grey icon keeps a grey card.
    func colour(_ tone: KeyPath<Palette, Tone>, lightness: Double, chroma limit: Double) -> Color {
        let tone = self[keyPath: tone]
        return OKLCH(lightness: lightness, chroma: min(tone.chroma / Self.strongest, 1) * limit, hue: tone.hue).colour
    }
}

/// Björn Ottosson's perceptual colour space: equal lightness looks equally light in every hue.
struct OKLCH {
    let lightness: Double
    let chroma: Double
    /// In degrees.
    let hue: Double

    init(lightness: Double, chroma: Double, hue: Double) {
        self.lightness = lightness
        self.chroma = chroma
        self.hue = hue
    }

    /// Of sRGB values from 0 to 1.
    init(red: Double, green: Double, blue: Double) {
        func linear(_ v: Double) -> Double { v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4) }
        let (r, g, b) = (linear(red), linear(green), linear(blue))
        let long = cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
        let medium = cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
        let short = cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
        let a = 1.9779984951 * long - 2.4285922050 * medium + 0.4505937099 * short
        let c = 0.0259040371 * long + 0.7827717662 * medium - 0.8086757660 * short
        lightness = 0.2104542553 * long + 0.7936177850 * medium - 0.0040720468 * short
        chroma = hypot(a, c)
        hue = (atan2(c, a) * 180 / .pi + 360).truncatingRemainder(dividingBy: 360)
    }

    var colour: Color {
        let a = chroma * cos(hue * .pi / 180), b = chroma * sin(hue * .pi / 180)
        let long = pow(lightness + 0.3963377774 * a + 0.2158037573 * b, 3)
        let medium = pow(lightness - 0.1055613458 * a - 0.0638541728 * b, 3)
        let short = pow(lightness - 0.0894841775 * a - 1.2914855480 * b, 3)
        return Color(
            .sRGBLinear, red: 4.0767416621 * long - 3.3077115913 * medium + 0.2309699292 * short,
            green: -1.2684380046 * long + 2.6097574011 * medium - 0.3413193965 * short,
            blue: -0.0041960863 * long - 0.7034186147 * medium + 1.7076147010 * short)
    }
}
