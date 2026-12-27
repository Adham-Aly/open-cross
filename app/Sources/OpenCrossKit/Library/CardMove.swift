import CoreGraphics

/// Where an arrow key leads among cards of different widths and the rows inside them. It goes by what is seen, not by the order
/// in the list.
enum CardMove {
    enum Direction { case up, down, left, right }

    /// `frames` are those of everything that can be selected, in reading order. Without a selection every key starts at the first.
    static func next(from index: Int?, _ direction: Direction, among frames: [CGRect]) -> Int? {
        guard !frames.isEmpty else { return nil }
        guard let index, frames.indices.contains(index) else { return 0 }
        let here = frames[index]
        let nearest = frames.indices.compactMap { other in distance(from: here, direction, to: frames[other]).map { (other, $0) } }
            .min { $0.1 < $1.1 }
        if let nearest { return nearest.0 }
        // At the end of a row left and right go on in the next one.
        return switch direction {
        case .left: max(index - 1, 0)
        case .right: min(index + 1, frames.count - 1)
        case .up, .down: index
        }
    }

    /// Nil when it does not lie in this direction.
    private static func distance(from here: CGRect, _ direction: Direction, to there: CGRect) -> CGFloat? {
        let x = max(0, there.minX - here.maxX, here.minX - there.maxX)
        let y = max(0, there.minY - here.maxY, here.minY - there.maxY)
        // The middle only decides between equally near ones.
        switch direction {
        case .up: return there.maxY <= here.minY + 1 ? y + 2 * x + abs(there.midX - here.midX) / 100 : nil
        case .down: return there.minY >= here.maxY - 1 ? y + 2 * x + abs(there.midX - here.midX) / 100 : nil
        case .left: return there.maxX <= here.minX + 1 && y == 0 ? x + abs(there.midY - here.midY) / 100 : nil
        case .right: return there.minX >= here.maxX - 1 && y == 0 ? x + abs(there.midY - here.midY) / 100 : nil
        }
    }
}
