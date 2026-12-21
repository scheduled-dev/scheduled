use crate::gateway::{Problem, ProblemCode, ProblemRemedy};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Authentication,
    AuthenticationExpired,
    InvalidRequest,
    TooLarge,
    MissingResource,
    Conflict,
    StaleResource,
    StaleCursor,
    Deadline,
    DependencyUnavailable,
    UnknownOutcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RpcCode {
    Unauthenticated,
    InvalidArgument,
    ResourceExhausted,
    NotFound,
    AlreadyExists,
    FailedPrecondition,
    DeadlineExceeded,
    Unavailable,
    Unknown,
}

struct Definition {
    http: u16,
    rpc: RpcCode,
    code: ProblemCode,
    slug: &'static str,
    remedy: ProblemRemedy,
    title: &'static str,
    retryable: bool,
}

impl Failure {
    fn definition(self) -> Definition {
        use Failure::*;
        use ProblemCode as Code;
        use ProblemRemedy as Remedy;
        use RpcCode as Rpc;
        let (http, rpc, code, slug, remedy, title, retryable) = match self {
            Authentication => (
                401,
                Rpc::Unauthenticated,
                Code::Unauthenticated,
                "unauthenticated",
                Remedy::SignIn,
                "Device authentication required.",
                false,
            ),
            AuthenticationExpired => (
                401,
                Rpc::Unauthenticated,
                Code::Expired,
                "expired",
                Remedy::SignIn,
                "Device authentication expired.",
                false,
            ),
            InvalidRequest => (
                400,
                Rpc::InvalidArgument,
                Code::InvalidRequest,
                "invalid_request",
                Remedy::Refresh,
                "Invalid request.",
                false,
            ),
            TooLarge => (
                413,
                Rpc::ResourceExhausted,
                Code::TooLarge,
                "too_large",
                Remedy::ReduceSize,
                "The request is too large.",
                false,
            ),
            MissingResource => (
                404,
                Rpc::NotFound,
                Code::Concealed,
                "concealed",
                Remedy::CheckAccess,
                "Resource unavailable.",
                false,
            ),
            Conflict => (
                409,
                Rpc::AlreadyExists,
                Code::Conflict,
                "conflict",
                Remedy::Refresh,
                "The request conflicts with an earlier request.",
                false,
            ),
            StaleResource => (
                412,
                Rpc::FailedPrecondition,
                Code::Stale,
                "stale",
                Remedy::Refresh,
                "Refresh the resource before saving.",
                false,
            ),
            StaleCursor => (
                410,
                Rpc::FailedPrecondition,
                Code::Expired,
                "expired",
                Remedy::Resnapshot,
                "Refresh the workspace snapshot.",
                false,
            ),
            Deadline => (
                503,
                Rpc::DeadlineExceeded,
                Code::Unavailable,
                "unavailable",
                Remedy::Wait,
                "The request timed out.",
                true,
            ),
            DependencyUnavailable => (
                503,
                Rpc::Unavailable,
                Code::Unavailable,
                "unavailable",
                Remedy::Wait,
                "Try again shortly.",
                true,
            ),
            UnknownOutcome => (
                503,
                Rpc::Unknown,
                Code::Indeterminate,
                "indeterminate",
                Remedy::CheckActivity,
                "Check Activity for the outcome.",
                false,
            ),
        };
        Definition {
            http,
            rpc,
            code,
            slug,
            remedy,
            title,
            retryable,
        }
    }

    pub fn rpc_code(self) -> RpcCode {
        self.definition().rpc
    }

    pub fn problem(self, trace_id: String) -> Problem {
        let failure = self.definition();
        Problem {
            r#type: format!("urn:scheduled:error:{}", failure.slug),
            title: failure.title.into(),
            status: i64::from(failure.http),
            trace_id,
            retryable: failure.retryable,
            remedy: failure.remedy,
            code: failure.code,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_and_precondition_have_distinct_client_and_rpc_remedies() {
        let deadline = Failure::Deadline.problem("fixture-deadline".into());
        assert_eq!(deadline.remedy, ProblemRemedy::Wait);
        assert_eq!(Failure::Deadline.rpc_code(), RpcCode::DeadlineExceeded);
        assert!(deadline.retryable);
        let stale = Failure::StaleResource.problem("fixture-stale".into());
        assert_eq!(stale.remedy, ProblemRemedy::Refresh);
        assert_eq!(
            Failure::StaleResource.rpc_code(),
            RpcCode::FailedPrecondition
        );
        assert!(!stale.retryable);
        let outcome = Failure::UnknownOutcome.problem("fixture-unknown".into());
        assert_eq!(outcome.remedy, ProblemRemedy::CheckActivity);
        assert!(!outcome.retryable);
    }
}
