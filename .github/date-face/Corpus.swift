import Foundation

let offers: [CGFloat] = [4096, 320, 164, 100.125, 12]
let corpus: [(kind: String, iso: String)] = {
  var rows: [(String, String)] = []
  for month in 1...12 {
    let mm = String(format: "%02d", month)
    for day in ["01", "09", "19"] {
      rows.append(("seed", "2026-\(mm)-\(day)"))
    }
    for pair in zip(
      ["0001", "0044", "0400", "1123", "1582", "2024", "2048", "9999"],
      ["28", "04", "16", "23", "27", "11", "03", "25"]
    ) {
      rows.append(("test", "\(pair.0)-\(mm)-\(pair.1)"))
    }
  }
  for iso in ["1582-10-04", "1582-10-15", "2000-02-29", "9999-12-31"] {
    rows.append(("boundary", iso))
  }
  for iso in ["", "2000-02-30", "1582-10-10", "??"] { rows.append(("invalid", iso)) }
  precondition(Set(rows.map { $0.1 }).count == rows.count)
  return rows
}()

func box(_ size: CGSize) -> [CGFloat] { [size.width, size.height] }
func frame(_ rect: CGRect) -> [CGFloat] { [rect.minX, rect.minY, rect.width, rect.height] }

struct Anatomy: Codable {
  let size: [CGFloat]
  var image: [CGFloat]?
  var label: [CGFloat]?
  var needed: [CGFloat]?
  var baseline: CGFloat?
  var font: [String: CGFloat]?
  var name: String?
  var layout: [Int]?
}

struct Row: Codable {
  let kind: String, iso: String, title: String?, accessible: String?, width: CGFloat
  let reference: Anatomy, pickerFit: [CGFloat], original: Anatomy
  let referenceAtWidth: Anatomy, proposedAtWidth: Anatomy?
  let proposed: Anatomy?
  let prediction: [CGFloat]?, month: [CGFloat]?, january: [CGFloat]?
}

struct Detached: Codable {
  let mounted: Bool, actualCategory: String, actualWeight: Int
  let pointSize: CGFloat, font: String
  let ambientCategory: String, ambientWeight: Int
}

struct ImageFit: Codable {
  let fit: [CGFloat], view: [CGFloat], image: [CGFloat], weight: Int
}
struct CaptureLog: Codable {
  let sampled: Detached?
  let icon: ImageFit?
  let originalSize: [CGFloat], resolvedSize: [CGFloat]
  let words: Int, fits: Int, elapsedMs: Double, available: Bool
}

struct Run: Codable {
  let category: String, rtl: Bool, scale: CGFloat, bold: Bool
  let captures: [String: CaptureLog], months: [Int]
  let rows: [Row]
  let alternatives: [String: [[CGFloat]?]]
}

struct Visit: Codable {
  let locale: String, language: String, languages: [String], zone: String
  let january: String
  let system: String, screen: [CGFloat], offers: [CGFloat]
  let runs: [String]
}
