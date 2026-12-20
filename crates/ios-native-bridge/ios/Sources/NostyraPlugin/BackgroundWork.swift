#if os(iOS)
import NostyraFFI
import Tauri
import UIKit

private struct BeginBackgroundWorkReply: Encodable {
    let id: UInt64?
}

private struct EndBackgroundWorkArgs: Decodable {
    let id: UInt64
}

extension NostyraPlugin {
    @objc func beginBackgroundWork(_ invoke: Invoke) {
        DispatchQueue.main.async {
            self.backgroundTaskLock.lock()
            let taskId = self.nextBackgroundTaskId
            self.nextBackgroundTaskId &+= 1
            self.backgroundTaskLock.unlock()

            var bgId: UIBackgroundTaskIdentifier = .invalid
            bgId = UIApplication.shared.beginBackgroundTask(withName: "nostyra-cloud-sync") { [weak self] in
                nostyra_background_work_expired(taskId)
                guard let self = self else {
                    if bgId != .invalid {
                        UIApplication.shared.endBackgroundTask(bgId)
                    }
                    return
                }
                self.backgroundTaskLock.lock()
                let removed = self.backgroundTasks.removeValue(forKey: taskId)
                self.backgroundTaskLock.unlock()
                let toEnd = removed ?? bgId
                if toEnd != .invalid {
                    UIApplication.shared.endBackgroundTask(toEnd)
                }
            }

            if bgId == .invalid {
                invoke.resolve(BeginBackgroundWorkReply(id: nil))
                return
            }

            self.backgroundTaskLock.lock()
            self.backgroundTasks[taskId] = bgId
            self.backgroundTaskLock.unlock()
            invoke.resolve(BeginBackgroundWorkReply(id: taskId))
        }
    }

    @objc func endBackgroundWork(_ invoke: Invoke) {
        let args: EndBackgroundWorkArgs
        do {
            args = try invoke.parseArgs(EndBackgroundWorkArgs.self)
        } catch {
            invoke.resolve([String: Bool]())
            return
        }
        DispatchQueue.main.async {
            self.backgroundTaskLock.lock()
            let bgId = self.backgroundTasks.removeValue(forKey: args.id)
            self.backgroundTaskLock.unlock()
            if let bgId = bgId, bgId != .invalid {
                UIApplication.shared.endBackgroundTask(bgId)
            }
            invoke.resolve([String: Bool]())
        }
    }
}
#endif
