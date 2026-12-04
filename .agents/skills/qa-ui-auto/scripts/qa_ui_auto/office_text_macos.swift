// Read the visible labels and their coordinates from the owning WebView screenshot.
import Foundation
import Vision

let handler = VNImageRequestHandler(url: URL(fileURLWithPath: CommandLine.arguments[1]))
let request = VNRecognizeTextRequest()
request.recognitionLevel = .accurate
request.recognitionLanguages = ["en-US"]
request.usesLanguageCorrection = false
try handler.perform([request])
let rows = (request.results ?? []).compactMap { observation -> [String: Any]? in
    guard let match = observation.topCandidates(1).first else { return nil }
    let box = observation.boundingBox
    return ["label": match.string, "x": box.midX, "y": 1 - box.midY]
}
let bytes = try JSONSerialization.data(withJSONObject: rows)
FileHandle.standardOutput.write(bytes)
