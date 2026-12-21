// Generated from contracts/openapi/v1.json.
import Foundation

public struct CommandResult: Codable, Equatable, Sendable {
    public let operation: String
    public let version: Int64
    public let cursor: String
    public let resource: String?
}

public enum ProblemRemedy: String, Codable, Sendable {
    case sign_in = "sign_in"
    case check_access = "check_access"
    case refresh = "refresh"
    case resnapshot = "resnapshot"
    case review = "review"
    case wait = "wait"
    case reconnect = "reconnect"
    case check_activity = "check_activity"
    case stop = "stop"
    case reduce_size = "reduce_size"
}

public enum ProblemCode: String, Codable, Sendable {
    case invalid_request = "invalid_request"
    case unauthenticated = "unauthenticated"
    case denied = "denied"
    case concealed = "concealed"
    case expired = "expired"
    case stale = "stale"
    case conflict = "conflict"
    case invalid = "invalid"
    case unavailable = "unavailable"
    case throttled = "throttled"
    case indeterminate = "indeterminate"
    case changed_context = "changed_context"
    case too_large = "too_large"
    case missing_version = "missing_version"
}

public struct Problem: Codable, Equatable, Sendable {
    public let `type`: String
    public let title: String
    public let status: Int64
    public let traceId: String
    public let retryable: Bool
    public let remedy: ProblemRemedy
    public let code: ProblemCode
}
