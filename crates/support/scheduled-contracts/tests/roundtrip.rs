#[cfg(feature = "protobuf")]
use prost::Message;
use scheduled_contracts::gateway::{CommandResult, Problem, ProblemCode, ProblemRemedy};
#[cfg(feature = "protobuf")]
use scheduled_contracts::v1::Applied;

const RESULT: &str = include_str!("../../../../fixtures/contracts/command-result.json");
const PROBLEM: &str = include_str!("../../../../fixtures/contracts/problem.json");

#[test]
fn gateway_goldens() {
    let result: CommandResult = serde_json::from_str(RESULT).unwrap();
    assert_eq!(result.version, 5);
    assert_eq!(result.operation, "op9");
    assert_eq!(result.resource, None);
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        serde_json::from_str::<serde_json::Value>(RESULT).unwrap()
    );

    let problem: Problem = serde_json::from_str(PROBLEM).unwrap();
    assert_eq!(problem.code, ProblemCode::Stale);
    assert_eq!(problem.remedy, ProblemRemedy::Refresh);
    assert_eq!(
        serde_json::to_value(problem).unwrap(),
        serde_json::from_str::<serde_json::Value>(PROBLEM).unwrap()
    );
    assert!(serde_json::from_str::<Problem>(&PROBLEM.replace("\"stale\"", "\"unknown\"")).is_err());
}

#[test]
#[cfg(feature = "protobuf")]
fn protobuf_golden() {
    let bytes = b"\x0a\x03op9\x12\x06\x0a\x02r9\x10\x05\x1a\x02c9";
    let message = Applied::decode(bytes.as_slice()).unwrap();
    assert_eq!(message.operation_id, "op9");
    assert_eq!(message.resource.as_ref().unwrap().version, 5);
    assert_eq!(message.encode_to_vec(), bytes);
}
