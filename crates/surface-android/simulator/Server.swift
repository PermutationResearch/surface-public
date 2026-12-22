// Takes the runner's requests on 127.0.0.1. Every program and web page on this
// computer can reach that, so a request needs the secret that Surface made up
// when it started the runner. Nothing here is of iOS, so a test runs it on a Mac.
import Foundation
import Network

/// One request at a time, each answered on the main thread.
final class Server {
    let listener: NWListener
    let token: String
    let answer: (Request) -> (Int, Data)
    var done = false
    var last = Date()

    init(port: UInt16, token: String, answer: @escaping (Request) -> (Int, Data)) throws {
        self.token = token
        self.answer = answer
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: port)!)
        parameters.allowLocalEndpointReuse = true
        listener = try NWListener(using: parameters)
    }

    func start() {
        listener.newConnectionHandler = { [weak self] connection in
            connection.start(queue: .global())
            self?.read(connection, Data())
        }
        listener.start(queue: .global())
    }

    func read(_ connection: NWConnection, _ had: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 1 << 20) { data, _, finished, error in
            var got = had
            if let data { got.append(data) }
            // Refused before its body is read, and without counting as use.
            if let head = Request.head(got), !self.allows(head) {
                self.reply(connection, 401, Data(#"{"detail":"the runner only listens to the Surface that started it"}"#.utf8))
            } else if let request = Request(got) {
                DispatchQueue.main.async {
                    self.last = Date()
                    if request.path == "/quit" {
                        // Not before the answer is out, as the runner then ends.
                        return self.reply(connection, 200, Data(#"{"ok":true}"#.utf8)) {
                            DispatchQueue.main.async { self.done = true }
                        }
                    }
                    let (status, body) = self.answer(request)
                    self.reply(connection, status, body, xml: status == 200 && request.path == "/tree")
                }
            } else if finished || error != nil {
                connection.cancel()
            } else {
                self.read(connection, got)
            }
        }
    }

    /// Without a secret of its own it listens to nobody.
    func allows(_ head: String) -> Bool {
        !token.isEmpty && Request.field("authorization", in: head) == "Bearer " + token
    }

    func reply(_ connection: NWConnection, _ status: Int, _ body: Data, xml: Bool = false, then: @escaping () -> Void = {}) {
        let head = "HTTP/1.1 \(status) \(status == 200 ? "OK" : "Error")\r\nContent-Type: \(xml ? "text/xml" : "application/json")\r\nContent-Length: \(body.count)\r\nConnection: close\r\n\r\n"
        connection.send(content: Data(head.utf8) + body, completion: .contentProcessed { _ in
            connection.cancel()
            then()
        })
    }
}

struct Request {
    let path: String
    let json: [String: Any]

    /// Nil until the whole request has come.
    init?(_ data: Data) {
        guard let head = Self.head(data), let end = data.range(of: Self.end) else { return nil }
        let length = Self.field("content-length", in: head).flatMap { Int($0) } ?? 0
        let body = data[end.upperBound...]
        guard body.count >= length else { return nil }
        path = head.split(separator: " ").dropFirst().first.map(String.init) ?? "/"
        json = (try? JSONSerialization.jsonObject(with: Data(body))) as? [String: Any] ?? [:]
    }

    static let end = Data("\r\n\r\n".utf8)

    static func head(_ data: Data) -> String? {
        data.range(of: end).map { String(decoding: data[..<$0.lowerBound], as: UTF8.self) }
    }

    static func field(_ name: String, in head: String) -> String? {
        head.split(separator: "\r\n").dropFirst()
            .first { $0.lowercased().hasPrefix(name + ":") }
            .map { $0.dropFirst(name.count + 1).trimmingCharacters(in: .whitespaces) }
    }
}
