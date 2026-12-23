import Foundation
import Security

enum RaKeychainError: Error, Equatable {
    case encodingFailed
    case decodingFailed
    case keychainStatus(OSStatus)
}

/// Stores the RetroAchievements username and token as a single device-bound Keychain item
/// (`ThisDeviceOnly`: excluded from iCloud Keychain sync and device backups).
final class RaKeychainStore {
    static let defaultService = "com.nostyra.launcher.retroachievements"
    static let defaultAccount = "credentials"

    private struct Payload: Codable {
        let user: String
        let token: String
    }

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

    func save(user: String, token: String) throws {
        let data: Data
        do {
            data = try JSONEncoder().encode(Payload(user: user, token: token))
        } catch {
            throw RaKeychainError.encodingFailed
        }

        lock.lock()
        defer { lock.unlock() }

        var add = baseQuery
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
            let updateStatus = SecItemUpdate(baseQuery as CFDictionary, update as CFDictionary)
            guard updateStatus == errSecSuccess else {
                throw RaKeychainError.keychainStatus(updateStatus)
            }
            return
        }
        throw RaKeychainError.keychainStatus(addStatus)
    }

    func load() throws -> (user: String, token: String)? {
        lock.lock()
        defer { lock.unlock() }

        var query = baseQuery
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne

        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound {
            return nil
        }
        guard status == errSecSuccess else {
            throw RaKeychainError.keychainStatus(status)
        }
        guard let data = result as? Data,
              let payload = try? JSONDecoder().decode(Payload.self, from: data) else {
            throw RaKeychainError.decodingFailed
        }
        return (payload.user, payload.token)
    }

    func clear() throws {
        lock.lock()
        defer { lock.unlock() }

        let status = SecItemDelete(baseQuery as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw RaKeychainError.keychainStatus(status)
        }
    }
}
