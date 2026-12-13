import CallKit
import HailModel

enum CallKitErrors {
    static func transactionFailure(_ error: any Error) -> CoreFailure {
        guard let refusal = error as? CXErrorCodeRequestTransactionError else {
            return .code(.failed)
        }
        switch refusal.code {
        case .unknownCallUUID: return .code(.notFound)
        case .callUUIDAlreadyExists: return .code(.alreadyExists)
        case .maximumCallGroupsReached: return .code(.refused)
        case .emptyTransaction, .invalidAction: return .code(.invalidArgument)
        case .unentitled, .unknownCallProvider: return .code(.unavailable)
        case .callIsProtected: return .code(.forbidden)
        case .unknown: return .code(.failed)
        @unknown default: return .code(.failed)
        }
    }

    static func incomingRefusal(_ error: any Error) -> String {
        guard let refusal = error as? CXErrorCodeIncomingCallError else {
            return "unexpected error"
        }
        switch refusal.code {
        case .filteredByDoNotDisturb: return "filtered by do not disturb"
        case .filteredByBlockList: return "filtered by the block list"
        case .callUUIDAlreadyExists: return "call UUID already exists"
        case .unentitled: return "unentitled"
        case .unknown: return "unknown"
        default: return "code \(refusal.code.rawValue)"
        }
    }
}
