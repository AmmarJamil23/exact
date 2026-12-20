import UIKit

struct ExactSceneCovered { let whole: UInt32 }
struct ExactScenePaint { let radius: CGFloat }
enum ImagePriority { case visible, lookahead }
struct LoadedImage { let image: UIImage }

class SceneImageView: UIView { func cancelImage() {} }

final class TestLoader {
  var source = ""
  var radius: CGFloat = 14
  var replies: [(Result<LoadedImage, Error>) -> Void] = []
  var tickets: [UUID] = []
  var cancelled: [UUID] = []
  var cached: UIImage?
  var events: [String] = []

  func load(
    _ url: URL, pixels: CGSize, fit: UInt32, scale: CGFloat, priority: ImagePriority,
    done: @escaping (Result<LoadedImage, Error>) -> Void
  ) -> UUID {
    precondition(url.absoluteString == source && fit == 3 && priority == .visible)
    precondition(pixels.width == 23 * scale && pixels.height == pixels.width && scale > 1)
    let ticket = UUID()
    tickets.append(ticket)
    replies.append(done)
    if let cached { done(.success(LoadedImage(image: cached))) }
    return ticket
  }

  func cancel(_ url: URL, _ ticket: UUID) { cancelled.append(ticket) }
}

@MainActor
extension SessionView {
  var imageLoader: TestLoader { snapshot!.loader }
  func currentImageSource(_ scene: Snapshot, _ id: UInt32) -> String {
    precondition(id == 5)
    return imageLoader.source
  }
  func currentImage(_ id: UInt32, _ generation: UInt32, _ source: String, _ kind: UInt32?)
    -> Snapshot?
  {
    imageLoader.source == source ? snapshot : nil
  }
  func imageFace(_ id: UInt32) { preconditionFailure("duplicate load") }
}

@MainActor func syncImageLoadSourceHook(
  _: SessionView, _: UInt32, _: UInt32, _: UInt32, _: String
) {}

@MainActor func notifyImageLoadedHook(
  _ view: SessionView, _ id: UInt32, _: UInt32, _: UInt32, _ src: String, _: UIView?
) {
  precondition(id == 5)
  view.imageLoader.events.append(src)
}

@MainActor func notifyImageFailedHook(
  _ view: SessionView, _ id: UInt32, _: UInt32, _: UInt32, _ src: String, _: UIView?
) {
  precondition(id == 5)
  view.imageLoader.events.append("failed " + src)
}

func paintRadii(_ paint: ExactScenePaint) -> Radii {
  Array(repeating: (paint.radius, paint.radius), count: 4)
}

@main
@MainActor
struct TabImageProbe {
  static func main() {
    let window = UIWindow(frame: UIScreen.main.bounds)
    let session = SessionView(frame: window.bounds)
    window.addSubview(session)
    window.isHidden = false
    defer {
      session.detachTabBarHost()
      window.isHidden = true
    }
    let snapshot = Snapshot()
    session.snapshot = snapshot
    snapshot.all = [1, 10, 2, 3, 4, 5]
    snapshot.parents = [1: -1, 10: 1, 2: 1, 3: 2, 4: 2, 5: 4]
    snapshot.kids = [1: [10, 2], 2: [3, 4], 4: [5]]
    snapshot.tabBarRow = ExactSceneTabBar(
      node: 2, outlet: 10, selected_index: 0, hidden: 0, accessory: 0)
    snapshot.itemRows[3] = ExactSceneTabBarItem(node: 3, bar: 2, ordinal: 0, flags: 1)
    snapshot.itemRows[4] = ExactSceneTabBarItem(node: 4, bar: 2, ordinal: 1, flags: 8)
    snapshot.sideTexts.texts[3] = "4:Home5:house0:"
    let loader = session.imageLoader
    let a = "https://example.org/a"
    let b = "https://example.org/b"
    func show(_ source: String) {
      loader.source = source
      snapshot.sideTexts.texts[4] = source.isEmpty ? "7:Profile6:person0:" : "7:Profile5:photo0:"
      session.syncTabBarHost()
    }
    let red = UIGraphicsImageRenderer(size: CGSize(width: 80, height: 40)).image { context in
      UIColor.blue.setFill()
      context.fill(CGRect(x: 0, y: 0, width: 80, height: 40))
      UIColor.red.setFill()
      context.fill(CGRect(x: 20, y: 0, width: 40, height: 40))
    }
    func check(_ image: UIImage, _ radius: CGFloat) {
      precondition(image.renderingMode == .alwaysOriginal)
      precondition(image.size.width == 23 && image.scale > 1)
      let n = image.cgImage!.width
      let ctx = CGContext(
        data: nil, width: n, height: n, bitsPerComponent: 8, bytesPerRow: 4 * n,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
      ctx.setBlendMode(.copy)
      ctx.draw(image.cgImage!, in: CGRect(x: 0, y: 0, width: n, height: n))
      let data = Data(bytes: ctx.data!, count: n * n * 4)
      precondition(data[(n / 2 * n + 2) * 4] > 230, "cover crop")
      precondition(data[3] == (radius == 0 ? 255 : 0), "square corner")
      let inset = Int(image.scale * 2)
      precondition(data[4 * (n + 1) * inset + 3] == (radius == 14 ? 0 : 255), "corner radius")
    }
    show(a)
    let bar = session.subviews.compactMap { $0.next as? UITabBarController }.first!
    func face(_ label: String = "Profile") -> UIImage {
      if #available(iOS 18, *) {
        precondition(bar.tabs[1].accessibilityLabel == label)
        return bar.tabs[1].image!
      }
      let item = bar.viewControllers![1].tabBarItem!
      precondition(item.accessibilityLabel == label)
      return item.image!
    }
    let placeholder = face()
    precondition(tabOwnsImage(session, snapshot, 5) && !tabOwnsImage(session, snapshot, 3))
    precondition(loader.tickets.count == 1, "one demand")
    show(b)
    show(b)
    precondition(loader.tickets.count == 2 && loader.cancelled == [loader.tickets[0]])
    loader.replies[1](.success(LoadedImage(image: red)))
    loader.replies[0](.success(LoadedImage(image: placeholder)))
    check(face(), 14)
    loader.radius = 4
    show(b)
    check(face(), 4)
    loader.radius = 0
    show(b)
    check(face(), 0)
    precondition(loader.tickets.count == 2 && loader.events == [b])
    show(a)
    precondition(face() == placeholder, "previous user")
    show("")
    loader.replies[2](.success(LoadedImage(image: red)))
    precondition(face().isSymbolImage && face() != placeholder && loader.events == [b])
    loader.cached = red
    show(a)
    loader.replies[2](.failure(NSError(domain: "late", code: 1)))
    check(face(), 0)
    loader.cached = nil
    show(b)
    loader.replies[4](.failure(NSError(domain: "404", code: 404)))
    precondition(face() == placeholder && loader.events == [b, a, "failed " + b])
    show(a)
    snapshot.kids[2] = [3, 6]
    snapshot.itemRows[6] = ExactSceneTabBarItem(node: 6, bar: 2, ordinal: 1, flags: 0)
    snapshot.sideTexts.texts[6] = "4:More5:house0:"
    snapshot.itemRows[4] = nil
    session.syncTabBarHost()
    loader.replies[5](.success(LoadedImage(image: red)))
    precondition(
      loader.cancelled == [0, 2, 5].map { loader.tickets[$0] } && loader.events.count == 3)
    precondition(face("More").isSymbolImage)
    snapshot.kids[2] = [3, 4]
    snapshot.itemRows[4] = ExactSceneTabBarItem(node: 4, bar: 2, ordinal: 1, flags: 8)
    show(b)
    session.detachTabBarHost()
    loader.replies[6](.success(LoadedImage(image: red)))
    precondition(loader.cancelled.last == loader.tickets[6] && loader.events.count == 3)
    print("TAB_IMAGE_PASSED")
  }
}
