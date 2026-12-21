import Foundation
import ScheduledCoreBindings
import XCTest

final class WireTests: XCTestCase {
    func testGatewayGoldens() throws {
        let fixturePath = try XCTUnwrap(ProcessInfo.processInfo.environment["SCHEDULED_WIRE_FIXTURES"])
        let root = URL(fileURLWithPath: fixturePath, isDirectory: true)
        let result = try roundTrip(CommandResult.self, root.appending(path: "command-result.json"))
        XCTAssertEqual(result.operation, "op9")
        XCTAssertEqual(result.version, 5)
        XCTAssertNil(result.resource)
        let problemPath = root.appending(path: "problem.json")
        let problem = try roundTrip(Problem.self, problemPath)
        XCTAssertEqual(problem.code, .stale)
        XCTAssertEqual(problem.remedy, .refresh)
        let invalid = try String(contentsOf: problemPath, encoding: .utf8)
            .replacingOccurrences(of: "\"stale\"", with: "\"unknown\"")
        XCTAssertThrowsError(try JSONDecoder().decode(Problem.self, from: Data(invalid.utf8)))
    }

    func testProtobufGolden() throws {
        let bytes = Data([10, 3, 111, 112, 57, 18, 6, 10, 2, 114, 57, 16, 5, 26, 2, 99, 57])
        let value = try Scheduled_V1_Applied(serializedBytes: bytes)
        XCTAssertEqual(value.operationID, "op9")
        XCTAssertEqual(value.resource.version, 5)
        XCTAssertEqual(try value.serializedData(), bytes)
    }

    private func roundTrip<T: Codable>(_ type: T.Type, _ path: URL) throws -> T {
        let fixture = try Data(contentsOf: path)
        let value = try JSONDecoder().decode(type, from: fixture)
        let before = try XCTUnwrap(JSONSerialization.jsonObject(with: fixture) as? NSDictionary)
        let after = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode(value)) as? NSDictionary)
        XCTAssertEqual(before, after)
        return value
    }
}
