// Runs inside an iOS Simulator as a UI test, and serves Surface on
// 127.0.0.1:SURFACE_RUNNER_PORT: the screen in front as uiautomator-style XML,
// so Surface reads it as it reads Android's, and touches, typing and keys
// through Apple's XCUITest. It listens on this computer only.
import Network
import UIKit
import XCTest

final class SurfaceRunner: XCTestCase {
    func testServe() throws {
        let port = UInt16(ProcessInfo.processInfo.environment["SURFACE_RUNNER_PORT"] ?? "") ?? 8100
        let server = try Server(port: port)
        server.start()
        // It ends after ten minutes without a request, so one left by a Surface
        // that closed does not stay; Surface starts it again when needed.
        while !server.done && server.last.timeIntervalSinceNow > -600 {
            RunLoop.current.run(until: Date().addingTimeInterval(0.2))
        }
    }
}

/// One request at a time, each answered on the main thread, where XCUITest works.
final class Server {
    let listener: NWListener
    var done = false
    var last = Date()

    init(port: UInt16) throws {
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
            if let request = Request(got) {
                DispatchQueue.main.async {
                    self.last = Date()
                    let (status, body) = self.answer(request)
                    var head = "HTTP/1.1 \(status) \(status == 200 ? "OK" : "Error")\r\nContent-Type: application/json\r\nContent-Length: \(body.count)\r\nConnection: close\r\n\r\n"
                    if status == 200 && request.path == "/tree" { head = head.replacingOccurrences(of: "application/json", with: "text/xml") }
                    connection.send(content: Data(head.utf8) + body, completion: .contentProcessed { _ in connection.cancel() })
                }
            } else if finished || error != nil {
                connection.cancel()
            } else {
                self.read(connection, got)
            }
        }
    }

    func answer(_ request: Request) -> (Int, Data) {
        do {
            let fields = request.json
            switch request.path {
            case "/tree":
                let (app, id) = Screen.front(fields)
                return (200, Data(try Screen.xml(app, id).utf8))
            case "/front":
                return (200, json(["app": Screen.front(fields).1]))
            case "/size":
                let size = UIScreen.main.bounds.size
                return (200, json(["width": size.width, "height": size.height, "scale": UIScreen.main.scale, "ios": UIDevice.current.systemVersion, "model": UIDevice.current.model]))
            case "/tap":
                point(fields, "x", "y").tap()
            case "/press":
                point(fields, "x", "y").press(forDuration: (fields["ms"] as? Double ?? 700) / 1000)
            case "/swipe":
                let from = point(fields, "x0", "y0"), to = point(fields, "x1", "y1")
                let scale = UIScreen.main.scale
                let distance = hypot(((fields["x1"] as? Double ?? 0) - (fields["x0"] as? Double ?? 0)) / scale, ((fields["y1"] as? Double ?? 0) - (fields["y0"] as? Double ?? 0)) / scale)
                let seconds = max((fields["ms"] as? Double ?? 300) / 1000, 0.05)
                from.press(forDuration: 0.05, thenDragTo: to, withVelocity: XCUIGestureVelocity(max(distance / seconds, 50)), thenHoldForDuration: 0.05)
            case "/type":
                let text = fields["text"] as? String ?? ""
                Screen.front(fields).0.typeText(text)
            case "/delete":
                let count = min(fields["count"] as? Int ?? 1, 500)
                Screen.front(fields).0.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: count))
            case "/clear":
                // The cursor goes to the end of the field first, where deleting starts.
                let app = Screen.front(fields).0
                let field = app.descendants(matching: .any).matching(NSPredicate(format: "hasKeyboardFocus == true")).firstMatch
                guard field.exists else { return (409, json(["detail": "no field has the keyboard"])) }
                field.coordinate(withNormalizedOffset: CGVector(dx: 0.97, dy: 0.5)).tap()
                let length = ((field.value as? String) ?? "").count
                if length > 0 && (field.value as? String) != field.placeholderValue {
                    field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: min(length, 500)))
                }
            case "/home":
                XCUIDevice.shared.press(.home)
            case "/back":
                guard let back = try Screen.back(Screen.front(fields).0) else {
                    return (409, json(["detail": "this screen has no back button"]))
                }
                back.tap()
            case "/quit":
                done = true
            default:
                return (404, json(["detail": "no such call"]))
            }
            return (200, json(["ok": true]))
        } catch {
            return (500, json(["detail": "\(error)"]))
        }
    }

    /// A place given in pixels, as Surface counts them, touched in points.
    func point(_ fields: [String: Any], _ x: String, _ y: String) -> XCUICoordinate {
        let scale = UIScreen.main.scale
        let screen = XCUIApplication(bundleIdentifier: "com.apple.springboard")
        return screen.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: (fields[x] as? Double ?? 0) / scale, dy: (fields[y] as? Double ?? 0) / scale))
    }

    func json(_ value: [String: Any]) -> Data {
        (try? JSONSerialization.data(withJSONObject: value)) ?? Data("{}".utf8)
    }
}

struct Request {
    let path: String
    let json: [String: Any]

    /// Nil until the whole request has come.
    init?(_ data: Data) {
        guard let end = data.range(of: Data("\r\n\r\n".utf8)) else { return nil }
        let head = String(decoding: data[..<end.lowerBound], as: UTF8.self)
        let length = head.split(separator: "\r\n")
            .first { $0.lowercased().hasPrefix("content-length:") }
            .flatMap { Int($0.split(separator: ":")[1].trimmingCharacters(in: .whitespaces)) } ?? 0
        let body = data[end.upperBound...]
        guard body.count >= length else { return nil }
        path = head.split(separator: " ").dropFirst().first.map(String.init) ?? "/"
        json = (try? JSONSerialization.jsonObject(with: Data(body))) as? [String: Any] ?? [:]
    }
}

enum Screen {
    /// The app in front: the first of the running apps Surface names that is in
    /// front, or the home screen.
    static func front(_ fields: [String: Any]) -> (XCUIApplication, String) {
        for id in fields["running"] as? [String] ?? [] {
            let app = XCUIApplication(bundleIdentifier: id)
            if app.state == .runningForeground { return (app, id) }
        }
        return (XCUIApplication(bundleIdentifier: "com.apple.springboard"), "com.apple.springboard")
    }

    static func back(_ app: XCUIApplication) throws -> XCUIElement? {
        let bar = app.navigationBars.firstMatch
        guard bar.exists else { return nil }
        let button = bar.buttons.firstMatch
        let width = UIScreen.main.bounds.width
        return button.exists && button.frame.minX < width / 3 ? button : nil
    }

    static func xml(_ app: XCUIApplication, _ id: String) throws -> String {
        let snapshot = try app.snapshot()
        let scale = UIScreen.main.scale
        // Only the field being typed in has the keyboard; the snapshot does not say which.
        var typing: CGRect?
        if app.keyboards.count > 0 {
            let field = app.descendants(matching: .any).matching(NSPredicate(format: "hasKeyboardFocus == true")).firstMatch
            if field.exists { typing = field.frame }
        }
        var out = "<?xml version='1.0' encoding='UTF-8'?><hierarchy rotation=\"0\">"
        func add(_ node: XCUIElementSnapshot) {
            // The keys are typed with text, not touched one by one.
            if node.elementType == .keyboard { return }
            // What is scrolled out of sight is left out, as Android leaves it out.
            if !node.frame.isEmpty && !node.frame.intersects(UIScreen.main.bounds) { return }
            // iOS often wraps a control in a row of the same size and name: only
            // the inner one is kept, so each shows once.
            let named = !node.label.trimmingCharacters(in: .whitespaces).isEmpty
            let twin = (touchable(node.elementType) && covered(node, node.frame))
                || (named && node.children.contains { $0.frame == node.frame && $0.label == node.label })
            let kind = twin ? XCUIElement.ElementType.other : node.elementType
            let class_: String
            var clickable = false, scrollable = false, password = false, checked = false
            switch kind {
            case .button, .link, .menuItem, .tab, .segmentedControl, .icon, .disclosureTriangle, .popUpButton, .stepper, .incrementArrow, .decrementArrow:
                class_ = "ios.Button"; clickable = true
            case .cell:
                class_ = "ios.Cell"; clickable = true
            case .switch, .toggle, .checkBox, .radioButton:
                class_ = "ios.Switch"; clickable = true
                checked = (node.value as? String) == "1" || (node.value as? NSNumber)?.boolValue == true
            case .textField, .searchField, .textView:
                class_ = "ios.EditText"; clickable = true
            case .secureTextField:
                class_ = "ios.EditText"; clickable = true; password = true
            case .staticText:
                class_ = "ios.TextView"
            case .image:
                class_ = "ios.Image"
            case .scrollView, .table, .collectionView, .webView:
                class_ = "ios.ScrollView"; scrollable = true
            case .slider, .picker, .pickerWheel:
                class_ = "ios.Slider"; clickable = true
            default:
                class_ = "ios.View"
            }
            let value = node.value.map { "\($0)" } ?? ""
            let field = class_ == "ios.EditText"
            let name = twin ? "" : node.label.trimmingCharacters(in: .whitespacesAndNewlines)
            let text = password ? "" : field ? value : name
            let label = field ? name : (text == name ? "" : name)
            let f = node.frame
            let bounds = "[\(Int(f.minX * scale)),\(Int(f.minY * scale))][\(Int(f.maxX * scale)),\(Int(f.maxY * scale))]"
            let focused = field && typing.map { $0 == f } == true
            out += "<node class=\"\(class_)\" package=\"\(escape(id))\" text=\"\(escape(text))\" content-desc=\"\(escape(label))\" hint=\"\(escape(node.placeholderValue ?? ""))\" resource-id=\"\(escape(node.identifier))\" bounds=\"\(bounds)\" clickable=\"\(clickable)\" scrollable=\"\(scrollable)\" enabled=\"\(node.isEnabled)\" focused=\"\(focused)\" checked=\"\(checked)\" password=\"\(password)\" selected=\"\(node.isSelected)\">"
            // iOS can list the same element twice among its siblings.
            var seen = Set<String>()
            for child in node.children where child.label.isEmpty
                || seen.insert("\(child.elementType.rawValue) \(child.frame) \(child.label)").inserted {
                add(child)
            }
            out += "</node>"
        }
        add(snapshot)
        return out + "</hierarchy>"
    }

    /// Something to touch of the same size lies inside, under layers of that size.
    static func covered(_ node: XCUIElementSnapshot, _ frame: CGRect) -> Bool {
        node.children.contains { $0.frame == frame && (touchable($0.elementType) || covered($0, frame)) }
    }

    static func touchable(_ kind: XCUIElement.ElementType) -> Bool {
        [.button, .link, .menuItem, .tab, .icon, .cell, .switch, .toggle, .checkBox, .radioButton, .textField, .searchField, .textView, .secureTextField, .slider].contains(kind)
    }

    static func escape(_ text: String) -> String {
        text.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "\"", with: "&quot;")
            .replacingOccurrences(of: "<", with: "&lt;").replacingOccurrences(of: ">", with: "&gt;")
            .replacingOccurrences(of: "\n", with: "&#10;")
    }
}
