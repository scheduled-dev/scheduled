# Generated from contracts/openapi/v1.json.
from typing import Literal, NotRequired, TypedDict


class CommandResult(TypedDict):
    operation: str
    version: int
    cursor: str
    resource: NotRequired[str]


class Problem(TypedDict):
    type: str
    title: str
    status: int
    traceId: str
    retryable: bool
    remedy: Literal['sign_in', 'check_access', 'refresh', 'resnapshot', 'review', 'wait', 'reconnect', 'check_activity', 'stop', 'reduce_size']
    code: Literal['invalid_request', 'unauthenticated', 'denied', 'concealed', 'expired', 'stale', 'conflict', 'invalid', 'unavailable', 'throttled', 'indeterminate', 'changed_context', 'too_large', 'missing_version']
