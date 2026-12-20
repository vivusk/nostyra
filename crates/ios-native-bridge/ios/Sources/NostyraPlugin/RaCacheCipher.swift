import CryptoKit
import Foundation
import Security

enum RaCacheCipherError: Error, Equatable {
    case keyGenerationFailed(OSStatus)
    case keyNotFound
    case invalidKeyLength
    case keychainStatus(OSStatus)
    case encryptionFailed
    case invalidCiphertext
    case invalidPlaintext
}

/// Encrypts and decrypts the RetroAchievements offline response cache using AES-256-GCM
/// with a 32-byte random key stored in a device-bound Keychain item.
final class RaCacheCipher {
    static let defaultService = "com.nostyra.launcher.retroachievements"
    static let defaultAccount = "cache-key"
    private static let keyLength = 32

    private let service: String
    private let account: String
    private let lock = NSLock()

    init(service: String = defaultService, account: String = defaultAccount) {
        self.service = service
        self.account = account
    }

    private var baseQuery: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }

    func encrypt(_ plaintext: String) throws -> String {
        let key = try loadOrCreateKey()
        let sealed = try AES.GCM.seal(Data(plaintext.utf8), using: key)
        guard let combined = sealed.combined else {
            throw RaCacheCipherError.encryptionFailed
        }
        return combined.base64EncodedString()
    }

    func decrypt(_ ciphertext: String) throws -> String {
        guard let combined = Data(base64Encoded: ciphertext), !combined.isEmpty else {
            throw RaCacheCipherError.invalidCiphertext
        }
        let box: AES.GCM.SealedBox
        do {
            box = try AES.GCM.SealedBox(combined: combined)
        } catch {
            throw RaCacheCipherError.invalidCiphertext
        }
        let key = try loadExistingKey()
        let plaintext: Data
        do {
            plaintext = try AES.GCM.open(box, using: key)
        } catch {
            throw RaCacheCipherError.invalidCiphertext
        }
        guard let text = String(data: plaintext, encoding: .utf8) else {
            throw RaCacheCipherError.invalidPlaintext
        }
        return text
    }

    func clearKey() throws {
        lock.lock()
        defer { lock.unlock() }

        let status = SecItemDelete(baseQuery as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw RaCacheCipherError.keychainStatus(status)
        }
    }

    private func readKeyLocked() throws -> SymmetricKey? {
        var query = baseQuery
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne

        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound {
            return nil
        }
        guard status == errSecSuccess else {
            throw RaCacheCipherError.keychainStatus(status)
        }
        guard let data = result as? Data, data.count == Self.keyLength else {
            throw RaCacheCipherError.invalidKeyLength
        }
        return SymmetricKey(data: data)
    }

    private func loadExistingKey() throws -> SymmetricKey {
        lock.lock()
        defer { lock.unlock() }

        guard let key = try readKeyLocked() else {
            throw RaCacheCipherError.keyNotFound
        }
        return key
    }

    private func loadOrCreateKey() throws -> SymmetricKey {
        lock.lock()
        defer { lock.unlock() }

        if let existing = try readKeyLocked() {
            return existing
        }

        var raw = Data(count: Self.keyLength)
        let randomStatus = raw.withUnsafeMutableBytes { buffer in
            SecRandomCopyBytes(kSecRandomDefault, Self.keyLength, buffer.baseAddress!)
        }
        guard randomStatus == errSecSuccess else {
            throw RaCacheCipherError.keyGenerationFailed(randomStatus)
        }

        var add = baseQuery
        add[kSecValueData as String] = raw
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly

        let addStatus = SecItemAdd(add as CFDictionary, nil)
        if addStatus == errSecSuccess {
            return SymmetricKey(data: raw)
        }
        if addStatus == errSecDuplicateItem, let existing = try readKeyLocked() {
            return existing
        }
        throw RaCacheCipherError.keychainStatus(addStatus)
    }
}
