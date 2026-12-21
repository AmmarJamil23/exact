import ExactAppModules
import Foundation
import ImageIO
import Vision

import struct ExactModules.CallContext

private enum Scan: Sendable {
  case text
  case codes

  func read(_ bytes: [UInt8]) async throws -> [String] {
    let task = Task.detached {
      try Task.checkCancellation()
      guard let source = CGImageSourceCreateWithData(Data(bytes) as CFData, nil),
        CGImageSourceGetStatusAtIndex(source, 0) == .statusComplete
      else { throw CocoaError(.fileReadCorruptFile) }
      // Apply EXIF orientation and bound the decoded bitmap before recognition.
      let options: [CFString: Any] = [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceCreateThumbnailWithTransform: true,
        kCGImageSourceThumbnailMaxPixelSize: 4096,
      ]
      guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
      else { throw CocoaError(.fileReadCorruptFile) }
      try Task.checkCancellation()
      let handler = VNImageRequestHandler(cgImage: image)
      switch self {
      case .text:
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = false
        try handler.perform([request])
        return (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
      case .codes:
        let request = VNDetectBarcodesRequest()
        try handler.perform([request])
        return (request.results ?? []).compactMap(\.payloadStringValue)
      }
    }
    return try await withTaskCancellationHandler {
      let result = try await task.value
      try Task.checkCancellation()
      return result
    } onCancel: {
      task.cancel()
    }
  }
}

final class ScannerModule: ExactModule {
  func recognizeText(context: CallContext, args: LocalScanner_RecognizeTextArgs) async throws
    -> [String]
  {
    try await Scan.text.read(args.image)
  }

  func readBarcodes(context: CallContext, args: LocalScanner_ReadBarcodesArgs) async throws
    -> [String]
  {
    try await Scan.codes.read(args.image)
  }
}
