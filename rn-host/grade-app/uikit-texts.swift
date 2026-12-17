// Draws texts with UIKit on a Mac, laid out and drawn by TextKit the way React
// Native does it on an iPhone, three pixels to a unit on white. It is the
// picture Surface's Apple text is graded against when there is no iPhone and
// no iOS Simulator. See "Grade Apple's text without an iPhone" in the README.
//
//   uikit-texts texts.json out.png out-texts.json
//
// texts.json: [{"text", "size", "weight", "x", "y", "width", "color", "align"}],
// in units. `weight` counts as CSS does, `color` is "#rrggbb" and `align` may
// be "center"; the last two can be left out. out-texts.json is what `grade`
// takes as `--texts`.
//
// Two things are an iPhone's and not this program's own:
// - UIKit on a Mac gives a line the Mac's height, in whole units. An iPhone's
//   line is 2444/2048 of the font size with its baseline 1950/2048 down, so
//   every line is set to that.
// - A Mac thickens text for its own screens. An iPhone does not, so that is
//   switched off.
import UIKit

let args = CommandLine.arguments
guard args.count == 4 else {
    FileHandle.standardError.write("usage: uikit-texts texts.json out.png out-texts.json\n".data(using: .utf8)!)
    exit(2)
}
let asked = try! JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: args[1]))) as! [[String: Any]]
let weights: [(Int, UIFont.Weight)] = [
    (149, .ultraLight), (249, .thin), (349, .light), (449, .regular), (549, .medium),
    (649, .semibold), (749, .bold), (849, .heavy), (1000, .black),
]
let number = { (one: [String: Any], key: String) in (one[key] as! NSNumber).doubleValue }
// Yoga puts a box on whole pixels of the phone, and a text's box is rounded up to them.
let onPixels = { (v: Double) in (v * 3).rounded() / 3 }
let upToPixels = { (v: CGFloat) in (v * 3).rounded(.up) / 3 }

let format = UIGraphicsImageRendererFormat()
format.scale = 3
format.opaque = false
format.preferredRange = .standard
let screen = CGSize(width: 390, height: 844)
var found: [[String: Any]] = []
let image = UIGraphicsImageRenderer(size: screen, format: format).image { context in
    UIColor.white.setFill()
    context.fill(CGRect(origin: .zero, size: screen))
    context.cgContext.setShouldSmoothFonts(false)
    for one in asked {
        let text = one["text"] as! String
        let size = CGFloat(number(one, "size"))
        let weight = weights.first { Int(number(one, "weight")) <= $0.0 }!.1
        let at = CGPoint(x: onPixels(number(one, "x")), y: onPixels(number(one, "y")))
        let paragraph = NSMutableParagraphStyle()
        paragraph.minimumLineHeight = size * 2444 / 2048
        paragraph.maximumLineHeight = size * 2444 / 2048
        if (one["align"] as? String) == "center" { paragraph.alignment = .center }
        var ink = UIColor.black
        if let hex = one["color"] as? String, let rgb = UInt32(hex.dropFirst(), radix: 16) {
            let part = { (shift: UInt32) in CGFloat((rgb >> shift) & 255) / 255 }
            ink = UIColor(red: part(16), green: part(8), blue: part(0), alpha: 1)
        }
        let font = UIFont.systemFont(ofSize: size, weight: weight)
        let storage = NSTextStorage(string: text, attributes: [.font: font, .foregroundColor: ink, .paragraphStyle: paragraph])
        let container = NSTextContainer(size: CGSize(width: number(one, "width"), height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        let layout = NSLayoutManager()
        layout.usesFontLeading = false
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        layout.ensureLayout(for: container)
        let used = layout.usedRect(for: container)
        let glyphs = layout.glyphRange(for: container)
        let baseline = layout.lineFragmentRect(forGlyphAt: 0, effectiveRange: nil).minY + layout.location(forGlyphAt: 0).y
        layout.drawGlyphs(forGlyphRange: glyphs, at: CGPoint(x: at.x, y: at.y + size * 1950 / 2048 - baseline))
        found.append(["text": text, "x": at.x, "y": at.y, "w": upToPixels(used.width), "h": upToPixels(used.height)])
    }
}
try! image.pngData()!.write(to: URL(fileURLWithPath: args[2]))
try! JSONSerialization.data(withJSONObject: found, options: [.prettyPrinted, .sortedKeys]).write(to: URL(fileURLWithPath: args[3]))
