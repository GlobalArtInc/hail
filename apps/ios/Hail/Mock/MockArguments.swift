#if DEBUG
    import Foundation

    enum MockArguments {
        static func value(
            of flag: String, in arguments: [String] = ProcessInfo.processInfo.arguments
        ) -> String? {
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else {
                return nil
            }
            return arguments[index + 1]
        }
    }
#endif
