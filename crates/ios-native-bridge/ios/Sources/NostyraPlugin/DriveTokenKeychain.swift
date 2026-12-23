import Foundation
import Security

enum DriveTokenKeychainError: Error, Equatable {
    case encodingFailed
    case decodingFailed
    case keychainStatus(OSStatus)
}

/// Stores Google Drive OAuth refresh tokens in the iOS Keychain, keyed by the
/// account's stable Google Drive `permissionId` (`ThisDeviceOnly`: excluded from
/// iCloud Keychain sync and device backups).
final class DriveTokenKeychain {
    static let defaultService = "com.nostyra.launcher.google-drive"

    private let service: String
    private let lock = NSLock()

    init(service: String = defaultService) {
        self.service = service
    }

    private func baseQuery(accountId: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: accountId,
        ]
    }

    func save(accountId: String, token: String) throws {
        guard let data = token.data(using: .utf8) else {
            throw DriveTokenKeychainError.encodingFailed
        }

        lock.lock()
        defer { lock.unlock() }

        let base = baseQuery(accountId: accountId)
        var add = base
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly

        let addStatus = SecItemAdd(add as CFDictionary, nil)
        if addStatus == errSecSuccess {
            return
        }
        if addStatus == errSecDuplicateItem {
            let update: [String: Any] = [
                kSecValueData as String: data,
                kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            ]
            let updateStatus = SecItemUpdate(base as CFDictionary, update as CFDictionary)
            guard updateStatus == errSecSuccess else {
                throw DriveTokenKeychainError.keychainStatus(updateStatus)
            }
            return
        }
        throw DriveTokenKeychainError.keychainStatus(addStatus)
    }

    func load(accountId: String) throws -> String? {
        lock.lock()
        defer { lock.unlock() }

        var query = baseQuery(accountId: accountId)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne

        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound {
            return nil
        }
        guard status == errSecSuccess else {
            throw DriveTokenKeychainError.keychainStatus(status)
        }
        guard let data = result as? Data,
              let token = String(data: data, encoding: .utf8) else {
            throw DriveTokenKeychainError.decodingFailed
        }
        return token
    }

    // A switch awaiting confirmation survives in Keychain but not in memory.
    // Query account attributes only, never copy the stored credentials.
    func prune(keeping accounts: Set<String>) throws {
        lock.lock()
        defer { lock.unlock() }

        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecReturnAttributes as String: true,
            kSecMatchLimit as String: kSecMatchLimitAll,
        ]
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound { return }
        guard status == errSecSuccess else {
            throw DriveTokenKeychainError.keychainStatus(status)
        }
        guard let rows = result as? [[String: Any]] else {
            throw DriveTokenKeychainError.decodingFailed
        }
        for row in rows {
            guard let id = row[kSecAttrAccount as String] as? String else {
                throw DriveTokenKeychainError.decodingFailed
            }
            if !accounts.contains(id) { try deleteLocked(accountId: id) }
        }
    }

    func clear(accountId: String) throws {
        lock.lock()
        defer { lock.unlock() }

        try deleteLocked(accountId: accountId)
    }

    private func deleteLocked(accountId: String) throws {
        let status = SecItemDelete(baseQuery(accountId: accountId) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw DriveTokenKeychainError.keychainStatus(status)
        }
    }
}
