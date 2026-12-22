// Turns recorded speech into text on this Mac, with the speech model of macOS.
//   voice FILE LOCALE    print what is said in a sound file
//   voice list           print the languages that are ready
//   voice get LOCALE     let macOS download a language
import AVFoundation
import Speech

func stop(_ why: String, _ code: Int32) -> Never {
    FileHandle.standardError.write(Data((why + "\n").utf8))
    exit(code)
}

@main struct Voice {
    static func main() async {
        let words = Array(CommandLine.arguments.dropFirst())
        guard #available(macOS 26, *) else { stop("Speech needs macOS 26 or later.", 2) }
        do {
            if words == ["list"] {
                print(await SpeechTranscriber.installedLocales.map { $0.identifier(.bcp47) }.sorted().joined(separator: "\n"))
                return
            }
            guard words.count == 2 else { stop("voice FILE LOCALE | voice list | voice get LOCALE", 2) }
            guard let locale = await SpeechTranscriber.supportedLocale(equivalentTo: Locale(identifier: words[1])) else {
                stop("macOS does not know the language \(words[1]).", 3)
            }
            let ears = SpeechTranscriber(locale: locale, preset: .transcription)
            if words[0] == "get" {
                try await AssetInventory.assetInstallationRequest(supporting: [ears])?.downloadAndInstall()
                return
            }
            guard await SpeechTranscriber.installedLocales.contains(where: { $0.identifier(.bcp47) == locale.identifier(.bcp47) }) else {
                stop("The language \(words[1]) is not on this Mac yet.", 3)
            }
            let said = Task { try await ears.results.reduce(into: "") { $0 += String($1.text.characters) } }
            let analyzer = SpeechAnalyzer(modules: [ears])
            if let end = try await analyzer.analyzeSequence(from: AVAudioFile(forReading: URL(fileURLWithPath: words[0]))) {
                try await analyzer.finalizeAndFinish(through: end)
            } else {
                await analyzer.cancelAndFinishNow()
            }
            print(try await said.value.trimmingCharacters(in: .whitespacesAndNewlines))
        } catch {
            stop("Speech did not work: \(error.localizedDescription)", 1)
        }
    }
}
