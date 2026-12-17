// Asks iOS itself for the sizes Surface has to copy, and prints one per line:
// the room the system takes, bars, keyboards, controls and colours. Afterwards
// it shows a long list and prints where each frame of a flick puts it.
// Built and run by ios-probe.sh.
import UIKit

func say(_ name: String, _ value: Any) {
  print("\(name): \(value)")
  fflush(stdout)
}

func text(_ rect: CGRect) -> String { "\(rect.minX),\(rect.minY) \(rect.width)x\(rect.height)" }

final class Probe: UIViewController, UIScrollViewDelegate {
  let field = UITextField(frame: CGRect(x: 16, y: 100, width: 200, height: 34))
  let list = UIScrollView()
  var lastOffset = CGFloat(-1)

  override var supportedInterfaceOrientations: UIInterfaceOrientationMask { .allButUpsideDown }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    view.backgroundColor = .systemBackground
    view.addSubview(field)
    room("portrait")
    controls()
    bars()
    colours()
    NotificationCenter.default.addObserver(
      forName: UIResponder.keyboardWillShowNotification, object: nil, queue: .main
    ) { [self] note in
      let end = note.userInfo![UIResponder.keyboardFrameEndUserInfoKey] as! CGRect
      let time = note.userInfo![UIResponder.keyboardAnimationDurationUserInfoKey]!
      say("keyboard, type \(field.keyboardType.rawValue)", "\(text(end)) in \(time) s")
    }
    var at = 0.5
    func later(_ wait: Double, _ run: @escaping () -> Void) {
      at += wait
      DispatchQueue.main.asyncAfter(deadline: .now() + at, execute: run)
    }
    for type in [UIKeyboardType.default, .numberPad, .emailAddress] {
      later(0.5) { self.field.keyboardType = type; self.field.becomeFirstResponder() }
      later(1.5) { self.field.resignFirstResponder() }
    }
    later(0.5) { self.turn(.landscapeRight) }
    later(2) { self.room("landscape"); self.field.keyboardType = .default; self.field.becomeFirstResponder() }
    later(2) { self.field.resignFirstResponder(); self.turn(.portrait) }
    later(2) { self.showList() }
  }

  func turn(_ to: UIInterfaceOrientationMask) {
    view.window?.windowScene?.requestGeometryUpdate(.iOS(interfaceOrientations: to)) { say("turn failed", $0) }
  }

  func room(_ name: String) {
    let window = view.window!, edges = window.safeAreaInsets
    say("screen, \(name)", "\(window.bounds.width)x\(window.bounds.height) at \(window.screen.scale)")
    say("safe area, \(name)", "top \(edges.top) left \(edges.left) bottom \(edges.bottom) right \(edges.right)")
    say("status bar, \(name)", text(window.windowScene!.statusBarManager!.statusBarFrame))
  }

  func controls() {
    let all: [(String, UIView)] = [
      ("switch", UISwitch()), ("segments", UISegmentedControl(items: ["One", "Two"])), ("slider", UISlider()),
      ("stepper", UIStepper()), ("spinner", UIActivityIndicatorView(style: .medium)),
      ("large spinner", UIActivityIndicatorView(style: .large)), ("progress", UIProgressView()),
    ]
    for (name, control) in all {
      control.sizeToFit()
      say(name, "\(control.frame.width)x\(control.frame.height)")
    }
  }

  func bars() {
    let page = UIViewController()
    page.title = "Title"
    let pages = UINavigationController(rootViewController: page), tabs = UITabBarController()
    tabs.viewControllers = [pages]
    tabs.view.frame = view.bounds
    addChild(tabs)
    view.addSubview(tabs.view)
    tabs.view.layoutIfNeeded()
    say("navigation bar", text(pages.navigationBar.convert(pages.navigationBar.bounds, to: view)))
    say("tab bar", text(tabs.tabBar.convert(tabs.tabBar.bounds, to: view)))
    tabs.view.removeFromSuperview()
    tabs.removeFromParent()
  }

  func colours() {
    let all: [(String, UIColor)] = [
      ("label", .label), ("secondary label", .secondaryLabel), ("placeholder", .placeholderText),
      ("background", .systemBackground), ("second background", .secondarySystemBackground),
      ("separator", .separator), ("blue", .systemBlue), ("green", .systemGreen), ("red", .systemRed),
    ]
    for (name, colour) in all {
      let shades = [UIUserInterfaceStyle.light, .dark].map { style -> String in
        var (red, green, blue, alpha) = (CGFloat(0), CGFloat(0), CGFloat(0), CGFloat(0))
        colour.resolvedColor(with: UITraitCollection(userInterfaceStyle: style))
          .getRed(&red, green: &green, blue: &blue, alpha: &alpha)
        return "#" + [red, green, blue, alpha].map { String(format: "%02x", Int(($0 * 255).rounded())) }.joined()
      }
      say(name, "light \(shades[0]) dark \(shades[1])")
    }
  }

  func showList() {
    list.frame = view.bounds
    list.contentSize = CGSize(width: view.bounds.width, height: 20000)
    list.contentInsetAdjustmentBehavior = .never
    list.delegate = self
    for row in 0..<200 {
      let box = UIView(frame: CGRect(x: 0, y: row * 100, width: 2000, height: 50))
      box.backgroundColor = .systemTeal
      list.addSubview(box)
    }
    view.addSubview(list)
    CADisplayLink(target: self, selector: #selector(frame)).add(to: .main, forMode: .common)
    say("list", "ready to be flicked, keeps \(list.decelerationRate.rawValue) of its speed a millisecond")
  }

  @objc func frame(_ link: CADisplayLink) {
    let y = list.contentOffset.y
    if y != lastOffset {
      lastOffset = y
      say("at", String(format: "%.4f s %.3f", link.timestamp, y))
    }
  }

  func scrollViewWillEndDragging(
    _ list: UIScrollView, withVelocity speed: CGPoint, targetContentOffset end: UnsafeMutablePointer<CGPoint>
  ) {
    say("let go", "at \(list.contentOffset.y), \(speed.y) units a millisecond, will rest at \(end.pointee.y)")
  }
}

final class App: UIResponder, UIApplicationDelegate {
  var window: UIWindow?

  func application(
    _ app: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    window = UIWindow(frame: UIScreen.main.bounds)
    window?.rootViewController = Probe()
    window?.makeKeyAndVisible()
    return true
  }
}

UIApplicationMain(CommandLine.argc, CommandLine.unsafeArgv, nil, NSStringFromClass(App.self))
