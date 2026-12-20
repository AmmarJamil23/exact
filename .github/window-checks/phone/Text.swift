import Foundation
import Vision

let request = VNRecognizeTextRequest()
request.recognitionLevel = .accurate
let image = URL(fileURLWithPath: CommandLine.arguments[1])
try VNImageRequestHandler(url: image, options: [:]).perform([request])
for word in request.results ?? [] {
    if let best = word.topCandidates(1).first {
        print(best.string)
    }
}
