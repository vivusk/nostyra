#if os(iOS)
import AuthenticationServices
import Tauri
import UIKit

private struct WebAuthArgs: Decodable {
    let url: String
    let callbackScheme: String
}

private struct WebAuthReply: Encodable {
    let callbackUrl: String?
    let cancelled: Bool
}

private struct SaveDriveTokenArgs: Decodable {
    let accountId: String
    let token: String
}

private struct RetainDriveAccounts: Decodable {
    let accounts: [String]
}

private struct DriveAccountArgs: Decodable {
    let accountId: String
}

private struct LoadDriveTokenReply: Encodable {
    let token: String?
}

extension NostyraPlugin: ASWebAuthenticationPresentationContextProviding {
    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        if let window = manager.viewController?.view.window {
            return window
        }
        for scene in UIApplication.shared.connectedScenes {
            if let windowScene = scene as? UIWindowScene,
               let keyWindow = windowScene.windows.first(where: { $0.isKeyWindow }) {
                return keyWindow
            }
        }
        return UIWindow()
    }

    @objc func webAuthenticate(_ invoke: Invoke) {
        let args: WebAuthArgs
        do {
            args = try invoke.parseArgs(WebAuthArgs.self)
        } catch {
            invoke.reject("Invalid authentication request.")
            return
        }
        guard let authURL = URL(string: args.url) else {
            invoke.reject("Invalid authentication URL.")
            return
        }
        DispatchQueue.main.async {
            if self.activeAuthSession != nil {
                invoke.reject("Sign-in is already in progress.")
                return
            }
            var finished = false
            let session = ASWebAuthenticationSession(
                url: authURL,
                callbackURLScheme: args.callbackScheme
            ) { [weak self] callbackURL, error in
                DispatchQueue.main.async {
                    guard !finished else { return }
                    finished = true
                    self?.activeAuthSession = nil
                    if let callbackURL = callbackURL {
                        invoke.resolve(WebAuthReply(callbackUrl: callbackURL.absoluteString, cancelled: false))
                    } else if let authError = error as? ASWebAuthenticationSessionError,
                              authError.code == .canceledLogin {
                        invoke.resolve(WebAuthReply(callbackUrl: nil, cancelled: true))
                    } else {
                        invoke.reject("Google sign-in failed.")
                    }
                }
            }
            session.prefersEphemeralWebBrowserSession = false
            session.presentationContextProvider = self
            self.activeAuthSession = session
            if !session.start() && !finished {
                finished = true
                self.activeAuthSession = nil
                invoke.reject("Cannot start sign-in session.")
            }
        }
    }

    @objc func saveDriveToken(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(SaveDriveTokenArgs.self)
                try self.driveTokens.save(accountId: args.accountId, token: args.token)
                invoke.resolve([String: Bool]())
            } catch {
                invoke.reject("Cannot store Google Drive token.")
            }
        }
    }

    @objc func loadDriveToken(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(DriveAccountArgs.self)
                let token = try self.driveTokens.load(accountId: args.accountId)
                invoke.resolve(LoadDriveTokenReply(token: token))
            } catch {
                invoke.reject("Cannot read Google Drive token.")
            }
        }
    }

    @objc func pruneDriveTokens(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(RetainDriveAccounts.self)
                try self.driveTokens.prune(keeping: Set(args.accounts))
                invoke.resolve([String: Bool]())
            } catch {
                invoke.reject("Cannot clean up Google Drive tokens.")
            }
        }
    }

    @objc func clearDriveToken(_ invoke: Invoke) {
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let args = try invoke.parseArgs(DriveAccountArgs.self)
                try self.driveTokens.clear(accountId: args.accountId)
                invoke.resolve([String: Bool]())
            } catch {
                invoke.reject("Cannot remove Google Drive token.")
            }
        }
    }
}
#endif
