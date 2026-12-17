import CoreGraphics
import Foundation
import ImageIO
@preconcurrency import Sentry

// draw into a new opaque bitmap. no window, labels or source pixels are read.
private func png(_ layout: ReportLayout) -> Data? {
  let width = Int(layout.width)
  let height = Int(layout.height)
  guard
    let canvas = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
    )
  else { return nil }
  canvas.setFillColor(red: 1, green: 1, blue: 1, alpha: 1)
  canvas.fill(CGRect(x: 0, y: 0, width: width, height: height))
  for box in layout.boxes {
    guard box.x >= 0, box.y >= 0, (1...layout.width).contains(box.width),
      (1...layout.height).contains(box.height), box.x <= layout.width - box.width,
      box.y <= layout.height - box.height, (0...9).contains(box.radius)
    else { return nil }
    let rect = CGRect(
      x: Int(box.x), y: height - Int(box.y + box.height),
      width: Int(box.width), height: Int(box.height))
    let radius = CGFloat(box.radius)
    func channel(_ shift: Int) -> CGFloat { CGFloat((box.color >> shift) & 255) / 255 }
    canvas.setFillColor(red: channel(16), green: channel(8), blue: channel(0), alpha: 1)
    canvas.addPath(
      CGPath(roundedRect: rect, cornerWidth: radius, cornerHeight: radius, transform: nil))
    canvas.fillPath()
  }
  let data = NSMutableData()
  guard let image = canvas.makeImage(),
    let destination = CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil)
  else { return nil }
  CGImageDestinationAddImage(destination, image, nil)
  return CGImageDestinationFinalize(destination) ? data as Data : nil
}

func layoutFiles(_ details: ReportContext, deployment: ReportDeployment?) -> [Attachment] {
  guard let layout = details.layout, (1...640).contains(layout.width),
    (1...640).contains(layout.height),
    (1...64).contains(layout.boxes.count), (1...16384).contains(layout.hierarchy.count),
    details.attachments.count <= 2,
    !details.attachments.contains(where: {
      ["view-hierarchy.json", "screenshot.png"].contains($0.filename)
    })
  else { return [] }
  var includeImage = true
  var includeTree = true
  #if os(iOS)
    includeImage = deployment?.iosScreenshots != true
    includeTree = deployment?.mobileViewHierarchy != true
  #endif
  var remaining = details.attachments.reduce(128 * 1024) { $0 - $1.data.count }
  var files: [Attachment] = []
  if includeTree, layout.hierarchy.count <= remaining {
    files.append(
      Attachment(
        data: Data(layout.hierarchy), filename: "view-hierarchy.json",
        contentType: "application/json", attachmentType: .viewHierarchy))
    remaining -= layout.hierarchy.count
  }
  if includeImage, remaining > 0, let data = png(layout), data.count <= remaining {
    files.append(Attachment(data: data, filename: "screenshot.png", contentType: "image/png"))
  }
  return files
}
