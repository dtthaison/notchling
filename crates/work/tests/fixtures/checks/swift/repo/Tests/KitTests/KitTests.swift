import XCTest
@testable import Kit

final class KitTests: XCTestCase {
    func testQuarter() { XCTAssertEqual(quarter(8), 2) }
}
