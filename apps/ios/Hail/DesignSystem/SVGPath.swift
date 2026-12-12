import SwiftUI

enum SVGPath {
    private enum Token {
        case command(Character)
        case number(CGFloat)
    }

    static func path(_ data: String) -> Path {
        var path = Path()
        var tokens = tokenize(data)[...]
        var current = CGPoint.zero
        var subpathStart = CGPoint.zero
        var command: Character = "M"
        while let token = tokens.first {
            if case .command(let next) = token {
                command = next
                tokens = tokens.dropFirst()
                if next == "z" || next == "Z" {
                    path.closeSubpath()
                    current = subpathStart
                    continue
                }
            }
            let relative = command.isLowercase
            let letter = Character(command.uppercased())
            switch letter {
            case "M":
                let point = read(&tokens, 2, relative, current)
                path.move(to: CGPoint(x: point[0], y: point[1]))
                current = CGPoint(x: point[0], y: point[1])
                subpathStart = current
                command = relative ? "l" : "L"
            case "L":
                let point = read(&tokens, 2, relative, current)
                current = CGPoint(x: point[0], y: point[1])
                path.addLine(to: current)
            case "H":
                guard let value = takeNumber(&tokens) else { return path }
                current.x = relative ? current.x + value : value
                path.addLine(to: current)
            case "V":
                guard let value = takeNumber(&tokens) else { return path }
                current.y = relative ? current.y + value : value
                path.addLine(to: current)
            case "C":
                let origin = current
                guard let values = takeNumbers(&tokens, 6) else { return path }
                let offset = relative ? origin : .zero
                let first = CGPoint(x: values[0] + offset.x, y: values[1] + offset.y)
                let second = CGPoint(x: values[2] + offset.x, y: values[3] + offset.y)
                current = CGPoint(x: values[4] + offset.x, y: values[5] + offset.y)
                path.addCurve(to: current, control1: first, control2: second)
            case "A":
                guard let values = takeNumbers(&tokens, 7) else { return path }
                let target =
                    relative
                    ? CGPoint(x: current.x + values[5], y: current.y + values[6])
                    : CGPoint(x: values[5], y: values[6])
                addArc(
                    to: &path, from: current, radii: CGSize(width: values[0], height: values[1]),
                    rotation: values[2], large: values[3] != 0, sweep: values[4] != 0,
                    target: target)
                current = target
            default:
                assertionFailure("unsupported SVG path command \(command)")
                return path
            }
        }
        return path
    }

    private static func read(
        _ tokens: inout ArraySlice<Token>, _ count: Int, _ relative: Bool, _ origin: CGPoint
    ) -> [CGFloat] {
        guard let values = takeNumbers(&tokens, count) else {
            tokens = []
            return [origin.x, origin.y]
        }
        guard relative else {
            return values
        }
        return [values[0] + origin.x, values[1] + origin.y]
    }

    private static func takeNumber(_ tokens: inout ArraySlice<Token>) -> CGFloat? {
        guard case .number(let value)? = tokens.first else {
            assertionFailure("malformed SVG path")
            tokens = []
            return nil
        }
        tokens = tokens.dropFirst()
        return value
    }

    private static func takeNumbers(_ tokens: inout ArraySlice<Token>, _ count: Int) -> [CGFloat]? {
        var values: [CGFloat] = []
        for _ in 0..<count {
            guard let value = takeNumber(&tokens) else {
                return nil
            }
            values.append(value)
        }
        return values
    }

    private static func tokenize(_ data: String) -> [Token] {
        var tokens: [Token] = []
        var number = ""
        func flush() {
            if let value = Double(number) {
                tokens.append(.number(CGFloat(value)))
            }
            number = ""
        }
        for character in data {
            if character.isLetter {
                flush()
                tokens.append(.command(character))
            } else if character == "-" {
                flush()
                number = "-"
            } else if character == "." {
                if number.contains(".") {
                    flush()
                }
                number.append(character)
            } else if character.isNumber {
                number.append(character)
            } else {
                flush()
            }
        }
        flush()
        return tokens
    }

    private static func addArc(
        to path: inout Path,
        from start: CGPoint,
        radii: CGSize,
        rotation: CGFloat,
        large: Bool,
        sweep: Bool,
        target: CGPoint
    ) {
        guard start != target else {
            return
        }
        var rx = abs(radii.width)
        var ry = abs(radii.height)
        guard rx > 0, ry > 0 else {
            path.addLine(to: target)
            return
        }
        let phi = rotation * .pi / 180
        let cosPhi = cos(phi)
        let sinPhi = sin(phi)
        let halfX = (start.x - target.x) / 2
        let halfY = (start.y - target.y) / 2
        let x1 = cosPhi * halfX + sinPhi * halfY
        let y1 = -sinPhi * halfX + cosPhi * halfY
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry)
        if lambda > 1 {
            rx *= lambda.squareRoot()
            ry *= lambda.squareRoot()
        }
        let numerator = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1
        let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1
        let sign: CGFloat = large == sweep ? -1 : 1
        let factor = sign * max(0, numerator / denominator).squareRoot()
        let cx1 = factor * (rx * y1 / ry)
        let cy1 = factor * (-ry * x1 / rx)
        let centre = CGPoint(
            x: cosPhi * cx1 - sinPhi * cy1 + (start.x + target.x) / 2,
            y: sinPhi * cx1 + cosPhi * cy1 + (start.y + target.y) / 2)
        let startAngle = atan2((y1 - cy1) / ry, (x1 - cx1) / rx)
        let endAngle = atan2((-y1 - cy1) / ry, (-x1 - cx1) / rx)
        var delta = endAngle - startAngle
        if !sweep && delta > 0 {
            delta -= 2 * .pi
        } else if sweep && delta < 0 {
            delta += 2 * .pi
        }
        let segments = max(1, Int((abs(delta) / (.pi / 2)).rounded(.up)))
        let step = delta / CGFloat(segments)
        let handle = 4.0 / 3.0 * tan(step / 4)

        func point(_ angle: CGFloat) -> CGPoint {
            let x = rx * cos(angle)
            let y = ry * sin(angle)
            return CGPoint(
                x: cosPhi * x - sinPhi * y + centre.x, y: sinPhi * x + cosPhi * y + centre.y)
        }

        func tangent(_ angle: CGFloat) -> CGPoint {
            let x = -rx * sin(angle)
            let y = ry * cos(angle)
            return CGPoint(x: cosPhi * x - sinPhi * y, y: sinPhi * x + cosPhi * y)
        }

        for index in 0..<segments {
            let from = startAngle + step * CGFloat(index)
            let to = from + step
            let p0 = point(from)
            let p1 = point(to)
            let d0 = tangent(from)
            let d1 = tangent(to)
            let end = index == segments - 1 ? target : p1
            path.addCurve(
                to: end,
                control1: CGPoint(x: p0.x + handle * d0.x, y: p0.y + handle * d0.y),
                control2: CGPoint(x: p1.x - handle * d1.x, y: p1.y - handle * d1.y))
        }
    }
}
