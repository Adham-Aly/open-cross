import SwiftUI

/// What can be added, drawn as one knows it from Finder. The system's own pictures are no use here: other apps replace them.
struct AddPicture: View {
    enum Kind { case folder, archive, installer }

    @Environment(\.colorScheme) private var scheme
    let kind: Kind
    let size: CGFloat

    var body: some View {
        Group {
            switch kind {
            case .folder: folder
            case .archive: archive
            case .installer: installer
            }
        }
        .frame(width: size, height: size)
        .compositingGroup().shadow(color: .black.opacity(scheme == .dark ? 0.4 : 0.16), radius: size * 0.05, y: size * 0.03)
        .accessibilityHidden(true)
    }

    private func fade(_ top: (Double, Double, Double), _ bottom: (Double, Double, Double)) -> LinearGradient {
        LinearGradient(
            colors: [top, bottom].map { Color(.sRGB, red: $0.0, green: $0.1, blue: $0.2) }, startPoint: .top, endPoint: .bottom)
    }

    // MARK: A folder with a game in it

    private var folder: some View {
        ZStack(alignment: .bottom) {
            FolderBack().fill(fade((0.24, 0.62, 0.88), (0.18, 0.54, 0.82))).frame(width: size * 0.92, height: size * 0.74)
            RoundedRectangle(cornerRadius: size * 0.03, style: .continuous).fill(.white)
                .frame(width: size * 0.76, height: size * 0.56).padding(.bottom, size * 0.06)
            RoundedRectangle(cornerRadius: size * 0.075, style: .continuous).fill(fade((0.47, 0.82, 0.98), (0.28, 0.67, 0.9)))
                .overlay(alignment: .top) {
                    RoundedRectangle(cornerRadius: size * 0.075, style: .continuous).stroke(.white.opacity(0.5), lineWidth: size * 0.012)
                        .mask(alignment: .top) { Rectangle().frame(height: size * 0.05) }
                }
                .overlay {
                    Image(systemName: "gamecontroller.fill").resizable().scaledToFit().frame(width: size * 0.36)
                        .foregroundStyle(fade((0.1, 0.42, 0.68), (0.08, 0.36, 0.62)))
                }
                .frame(width: size * 0.92, height: size * 0.55)
        }
        .padding(.bottom, size * 0.08)
        .frame(maxHeight: .infinity, alignment: .bottom)
    }

    // MARK: A document with a zipper

    private var archive: some View {
        let width = size * 0.68, height = size * 0.86, fold = size * 0.22
        return ZStack(alignment: .top) {
            Page(fold: fold, corner: size * 0.05).fill(fade((1, 1, 1), (0.93, 0.93, 0.95)))
                .overlay { Page(fold: fold, corner: size * 0.05).stroke(.black.opacity(0.1), lineWidth: 1) }
            Fold(fold: fold).fill(fade((0.98, 0.98, 0.99), (0.82, 0.83, 0.86)))
            VStack(spacing: 0) {
                VStack(spacing: size * 0.012) {
                    ForEach(0..<7, id: \.self) { tooth in
                        RoundedRectangle(cornerRadius: size * 0.008).frame(width: size * 0.065, height: size * 0.027)
                            .offset(x: (tooth.isMultiple(of: 2) ? -1 : 1) * size * 0.03)
                    }
                }
                RoundedRectangle(cornerRadius: size * 0.03, style: .continuous).frame(width: size * 0.085, height: size * 0.13)
                    .overlay(alignment: .bottom) { Circle().fill(.white).frame(width: size * 0.036).padding(.bottom, size * 0.022) }
                    .padding(.top, size * 0.012)
            }
            .foregroundStyle(fade((0.96, 0.66, 0.22), (0.9, 0.5, 0.12)))
            .offset(x: -size * 0.05)
            Text(verbatim: "ZIP").font(.system(size: size * 0.15, weight: .bold, design: .rounded))
                .foregroundStyle(Color(white: 0.45)).padding(.top, size * 0.62)
        }
        .frame(width: width, height: height)
        .environment(\.colorScheme, .light)
    }

    // MARK: A window with an arrow into it

    private var installer: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.08, style: .continuous)
        return VStack(spacing: 0) {
            HStack(spacing: size * 0.045) {
                Spacer(minLength: 0)
                Capsule().frame(width: size * 0.06, height: size * 0.014)
                RoundedRectangle(cornerRadius: 1).stroke(lineWidth: size * 0.014).frame(width: size * 0.05, height: size * 0.05)
                Image(systemName: "xmark").font(.system(size: size * 0.062, weight: .bold))
            }
            .foregroundStyle(.white).padding(.horizontal, size * 0.06).frame(height: size * 0.16)
            .background(fade((0.44, 0.42, 0.95), (0.36, 0.33, 0.87)))
            VStack(spacing: size * 0.05) {
                Image(systemName: "arrow.down").font(.system(size: size * 0.25, weight: .bold))
                    .foregroundStyle(fade((0.44, 0.42, 0.95), (0.36, 0.33, 0.87)))
                Capsule().fill(Color(.sRGB, red: 0.86, green: 0.86, blue: 0.93)).frame(width: size * 0.56, height: size * 0.055)
                    .overlay(alignment: .leading) {
                        Capsule().fill(Color(.sRGB, red: 0.4, green: 0.38, blue: 0.91)).frame(width: size * 0.34)
                    }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(fade((1, 1, 1), (0.95, 0.95, 0.98)))
        }
        .frame(width: size * 0.9, height: size * 0.74)
        .clipShape(shape)
        .overlay { shape.strokeBorder(.black.opacity(0.1), lineWidth: 1) }
        .environment(\.colorScheme, .light)
    }
}

private struct FolderBack: Shape {
    func path(in rect: CGRect) -> Path {
        let corner = rect.width * 0.075, tab = rect.width * 0.36, step = rect.height * 0.11
        return Path { p in
            p.move(to: CGPoint(x: corner, y: rect.maxY))
            p.addArc(tangent1End: CGPoint(x: 0, y: rect.maxY), tangent2End: .zero, radius: corner)
            p.addArc(tangent1End: .zero, tangent2End: CGPoint(x: tab, y: 0), radius: corner)
            p.addLine(to: CGPoint(x: tab - corner, y: 0))
            p.addCurve(
                to: CGPoint(x: tab + corner, y: step), control1: CGPoint(x: tab + corner * 0.1, y: 0), control2: CGPoint(x: tab, y: step))
            p.addArc(tangent1End: CGPoint(x: rect.maxX, y: step), tangent2End: CGPoint(x: rect.maxX, y: rect.maxY), radius: corner)
            p.addArc(tangent1End: CGPoint(x: rect.maxX, y: rect.maxY), tangent2End: CGPoint(x: 0, y: rect.maxY), radius: corner)
            p.closeSubpath()
        }
    }
}

/// A sheet of paper whose top right corner is turned down.
private struct Page: Shape {
    let fold: CGFloat, corner: CGFloat

    func path(in rect: CGRect) -> Path {
        Path { p in
            p.move(to: CGPoint(x: corner, y: 0))
            p.addLine(to: CGPoint(x: rect.maxX - fold, y: 0))
            p.addLine(to: CGPoint(x: rect.maxX, y: fold))
            p.addArc(tangent1End: CGPoint(x: rect.maxX, y: rect.maxY), tangent2End: CGPoint(x: 0, y: rect.maxY), radius: corner)
            p.addArc(tangent1End: CGPoint(x: 0, y: rect.maxY), tangent2End: .zero, radius: corner)
            p.addArc(tangent1End: .zero, tangent2End: CGPoint(x: rect.maxX, y: 0), radius: corner)
            p.closeSubpath()
        }
    }
}

private struct Fold: Shape {
    let fold: CGFloat

    func path(in rect: CGRect) -> Path {
        Path { p in
            p.move(to: CGPoint(x: rect.maxX - fold, y: 0))
            p.addLine(to: CGPoint(x: rect.maxX, y: fold))
            p.addLine(to: CGPoint(x: rect.maxX - fold + fold * 0.18, y: fold))
            p.addArc(tangent1End: CGPoint(x: rect.maxX - fold, y: fold), tangent2End: CGPoint(x: rect.maxX - fold, y: 0), radius: fold * 0.18)
            p.closeSubpath()
        }
    }
}
