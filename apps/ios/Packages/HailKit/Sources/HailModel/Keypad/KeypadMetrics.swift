public struct KeypadMetrics: Equatable, Sendable {
    public static let tallKeySide = 72.0
    public static let shortestKeySide = 52.0
    public static let regionHeight = 132.0
    public static let minimumRegionHeight = 96.0
    public static let fallbackRegionHeight = 72.0

    private static let fixedHeight = 44.0 + 56.0 + 84.0 + 8.0

    public let keySide: Double
    public let keyGap: Double
    public let regionHeight: Double
    public let regionFits: Bool

    public init(availableHeight: Double, preferredRegion: Double = Self.regionHeight) {
        var side = Self.tallKeySide
        while side >= Self.shortestKeySide {
            let gap = Self.gap(for: side)
            let leftover =
                availableHeight - Self.fixedHeight - Self.gridHeight(side: side, gap: gap)
            if leftover >= Self.minimumRegionHeight {
                keySide = side
                keyGap = gap
                regionHeight = min(preferredRegion, leftover)
                regionFits = leftover >= preferredRegion
                return
            }
            side -= 4
        }
        let gap = Self.gap(for: Self.shortestKeySide)
        let leftover =
            availableHeight - Self.fixedHeight
            - Self.gridHeight(side: Self.shortestKeySide, gap: gap)
        keySide = Self.shortestKeySide
        keyGap = gap
        regionHeight = max(Self.fallbackRegionHeight, leftover)
        regionFits = leftover >= preferredRegion
    }

    private static func gap(for side: Double) -> Double {
        side >= 68 ? 10 : 8
    }

    private static func gridHeight(side: Double, gap: Double) -> Double {
        4 * side + 3 * gap
    }
}
