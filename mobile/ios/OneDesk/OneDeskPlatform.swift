import UIKit

@objc(OneDeskPlatform)
final class OneDeskPlatform: NSObject {
    @objc static func requiresMainQueueSetup() -> Bool { false }

    @objc func saved(_ resolve: @escaping (Any?) -> Void, reject: @escaping (String?, String?, Error?) -> Void) {
        resolve(SavedComputer.load() != nil)
    }

    @objc func forget(_ resolve: @escaping (Any?) -> Void, reject: @escaping (String?, String?, Error?) -> Void) {
        resolve(SavedComputer.remove())
    }

    @objc func paste(_ resolve: @escaping (Any?) -> Void, reject: @escaping (String?, String?, Error?) -> Void) {
        DispatchQueue.main.async { resolve(UIPasteboard.general.string) }
    }

    @objc func open(_ invite: String, saved: Bool, resolve: @escaping (Any?) -> Void,
                    reject: @escaping (String?, String?, Error?) -> Void) {
        DispatchQueue.main.async {
            guard let invitation = saved ? SavedComputer.load() : invite,
                  !invitation.isEmpty, invitation.utf8.count <= 2048 else {
                resolve("Cole o convite completo do OneDesk.")
                return
            }
            let scene = UIApplication.shared.connectedScenes
                .compactMap { $0 as? UIWindowScene }
                .first { $0.activationState == .foregroundActive }
            guard let root = scene?.windows.first(where: { $0.isKeyWindow })?.rootViewController,
                  root.presentedViewController == nil else {
                resolve("A tela de conexão não está disponível.")
                return
            }
            let viewer = SessionController(invite: invitation, saved: saved, finish: resolve)
            viewer.modalPresentationStyle = .fullScreen
            root.present(viewer, animated: true)
        }
    }
}
