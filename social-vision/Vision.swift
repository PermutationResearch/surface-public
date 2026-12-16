import Foundation
import ImageIO
import Vision

// One frame in, structured visual evidence out. Never open paths or URLs from clients.
struct Evidence: Encodable {
    let text: [String]
    let labels: [String]
}

let bytes = FileHandle.standardInput.readDataToEndOfFile()
guard let source = CGImageSourceCreateWithData(bytes as CFData, nil),
      let frame = CGImageSourceCreateThumbnailAtIndex(source, 0, [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceCreateThumbnailWithTransform: true,
        kCGImageSourceThumbnailMaxPixelSize: 1800
      ] as CFDictionary) else {
    FileHandle.standardError.write(Data("Invalid image".utf8))
    exit(1)
}
let ocr = VNRecognizeTextRequest()
ocr.recognitionLevel = .accurate
ocr.recognitionLanguages = ["en-US", "fr-FR"]
ocr.usesLanguageCorrection = true
let classifier = VNClassifyImageRequest()
do {
    try VNImageRequestHandler(cgImage: frame).perform([ocr, classifier])
    let lines = (ocr.results ?? []).compactMap { item -> String? in
        guard let top = item.topCandidates(1).first, top.confidence >= 0.35 else { return nil }
        return top.string
    }
    let labels = (classifier.results ?? []).filter { $0.confidence >= 0.16 }
        .prefix(6).map { $0.identifier.replacingOccurrences(of: "_", with: " ") }
    let result = Evidence(text: Array(lines.prefix(65)), labels: labels)
    FileHandle.standardOutput.write(try JSONEncoder().encode(result))
} catch {
    FileHandle.standardError.write(Data(error.localizedDescription.utf8))
    exit(1)
}
