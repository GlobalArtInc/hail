import SwiftUI

enum Icon: String {
    case phone
    case keypad
    case star
    case clock
    case users
    case search
    case chevronRight
    case chevronLeft
    case chevronDown
    case info
    case alert
    case warning
    case check
    case wifiOff
    case lock
    case lockOpen
    case user
    case sliders

    var pathData: String {
        switch self {
        case .phone:
            "M5 4h4l2 5-2.5 1.5a11 11 0 0 0 5 5L15 13l5 2v4a2 2 0 0 1-2 2A16 16 0 0 1 3 6a2 2 0 0 1 2-2z"
        case .keypad:
            "M5 4h2v2H5zM11 4h2v2h-2zM17 4h2v2h-2zM5 10h2v2H5zM11 10h2v2h-2zM17 10h2v2h-2zM5 16h2v2H5zM11 16h2v2h-2zM17 16h2v2h-2z"
        case .star:
            "M12 3l2.8 5.7 6.2.9-4.5 4.4 1 6.2L12 17.3 6.5 20.2l1-6.2L3 9.6l6.2-.9z"
        case .clock:
            "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 7v5l3 2"
        case .users:
            "M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7zM2 20a7 7 0 0 1 14 0M16 4.5a3.5 3.5 0 0 1 0 6.5M18 13.5a7 7 0 0 1 4 6.5"
        case .search:
            "M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zM20 20l-4-4"
        case .chevronRight:
            "M9 6l6 6-6 6"
        case .chevronLeft:
            "M15 6l-6 6 6 6"
        case .chevronDown:
            "M6 9l6 6 6-6"
        case .info:
            "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 11v5M12 8h.01"
        case .alert:
            "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM12 7v6M12 16h.01"
        case .warning:
            "M12 4L2.5 20h19zM12 10v4M12 17h.01"
        case .check:
            "M5 12l5 5 9-10"
        case .wifiOff:
            "M2 9a15 15 0 0 1 20 0M5 12.5a10 10 0 0 1 14 0M8.5 16a5 5 0 0 1 7 0M12 19.5h.01M3 3l18 18"
        case .lock:
            "M6 11h12v10H6zM8 11V7a4 4 0 0 1 8 0v4"
        case .lockOpen:
            "M6 11h12v10H6zM8 11V7a4 4 0 0 1 7.5-2"
        case .user:
            "M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM4 21a8 8 0 0 1 16 0"
        case .sliders:
            "M4 6h9M17 6h3M15 4v4M4 12h3M11 12h9M9 10v4M4 18h11M19 18h1M17 16v4"
        }
    }
}

struct IconShape: Shape {
    let icon: Icon

    func path(in rect: CGRect) -> Path {
        let scale = min(rect.width, rect.height) / 24
        return SVGPath.path(icon.pathData)
            .applying(CGAffineTransform(scaleX: scale, y: scale))
    }
}

struct IconView: View {
    let icon: Icon
    var size: CGFloat = 24

    init(_ icon: Icon, size: CGFloat = 24) {
        self.icon = icon
        self.size = size
    }

    var body: some View {
        IconShape(icon: icon)
            .stroke(
                style: StrokeStyle(lineWidth: 1.75 * size / 24, lineCap: .round, lineJoin: .round)
            )
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

struct DeleteDigitIcon: View {
    var body: some View {
        Image(systemName: "delete.left")
            .font(.system(size: 21, weight: .medium))
            .accessibilityHidden(true)
    }
}
