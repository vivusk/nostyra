import XCTest

final class RaCacheCipherTests: XCTestCase {
    private func makeCipher() -> RaCacheCipher {
        RaCacheCipher(
            service: "com.nostyra.launcher.test.cache.\(UUID().uuidString)",
            account: "cache-key"
        )
    }

    func testEncryptDecryptRoundTripAndFreshNonce() throws {
        let cipher = makeCipher()
        defer { try? cipher.clearKey() }

        let plaintext = #"{"Token":"test-token","Success":true}"#
        let first = try cipher.encrypt(plaintext)
        let second = try cipher.encrypt(plaintext)

        XCTAssertNotEqual(first, plaintext)
        XCTAssertNotEqual(first, second)
        XCTAssertFalse(first.contains("test-token"))
        XCTAssertFalse(second.contains("test-token"))

        XCTAssertEqual(try cipher.decrypt(first), plaintext)
        XCTAssertEqual(try cipher.decrypt(second), plaintext)
    }

    func testDecryptRejectsTamperedAndCorruptData() throws {
        let cipher = makeCipher()
        defer { try? cipher.clearKey() }

        let encrypted = try cipher.encrypt(#"{"Token":"secret-token","Success":true}"#)
        var bytes = try XCTUnwrap(Data(base64Encoded: encrypted))
        bytes[bytes.count - 1] ^= 0xFF
        let tampered = bytes.base64EncodedString()

        XCTAssertThrowsError(try cipher.decrypt(tampered))
        XCTAssertThrowsError(try cipher.decrypt(""))
        XCTAssertThrowsError(try cipher.decrypt("not-valid-base64!!!"))
        XCTAssertThrowsError(try cipher.decrypt(Data([1, 2, 3]).base64EncodedString()))
    }
}
