import Foundation

/// Publishes `_slatelink._tcp.local.` using native macOS Bonjour (`NetService`)
/// so clients on the same LAN can discover the host without external mDNS crates.
final class BonjourPublisher: NSObject, NetServiceDelegate {
    private var service: NetService?
    private(set) var isPublished = false

    func start(name: String, port: Int, fingerprint: String) {
        stop()
        let svc = NetService(domain: "local.", type: "_slatelink._tcp.", name: name, port: Int32(port))
        svc.delegate = self
        let txt: [String: Data] = [
            "fp": Data(fingerprint.utf8),
            "v": Data("1".utf8),
        ]
        svc.setTXTRecord(NetService.data(fromTXTRecord: txt))
        svc.publish()
        self.service = svc
    }

    func stop() {
        service?.stop()
        service = nil
        isPublished = false
    }

    func netServiceDidPublish(_ sender: NetService) {
        isPublished = true
    }

    func netService(_ sender: NetService, didNotPublish errorDict: [String : NSNumber]) {
        isPublished = false
    }
}
