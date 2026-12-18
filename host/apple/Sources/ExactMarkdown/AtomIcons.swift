// An inline atom's icon from an image source (LLP 1045.000 D2): an asset, an
// `app:/` file, a `data:` URL or an http(s) URL, read as an `image` reads it
// (`ImageLink.readIcon`) and decoded at the pill's size off the main thread, an
// SVG as the image host draws one (`SvgLink.documents`).
// The editor and reader keep the icon's room empty until it arrives, then
// restyle the field or invalidate the reader's layout and paint. An icon
// that cannot be read is logged with the step that
// failed, and its pill then keeps no room. A picture does not follow the
// appearance, as a browser's `<img>` does not: an app gives a face another
// source for another scheme.
import CoreGraphics
import ExactKit
import Foundation
import ImageIO
#if os(macOS)
import AppKit
package typealias AtomPlatformImage = NSImage
#else
import UIKit
package typealias AtomPlatformImage = UIImage
#endif

package enum AtomIcons {

    package static func symbol(_ source: String, size: CGFloat) -> AtomPlatformImage? {
        guard source.hasPrefix("symbol:sf/") else { return nil }
        let name = String(source.dropFirst("symbol:sf/".count))
        #if os(macOS)
        return NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(.init(pointSize: size, weight: .regular))
        #else
        return UIImage(systemName: name, withConfiguration: UIImage.SymbolConfiguration(pointSize: size))
        #endif
    }

    static func cached(_ source: String, pixels: Int) -> CGImage? {
        lock.lock(); defer { lock.unlock() }
        return decoded["\(pixels) \(source)"] ?? nil
    }

    private static let lock = NSLock()
    /// Each source's picture by its decode's longest side; a failed one is
    /// remembered as none, so it is not read again.
    nonisolated(unsafe) private static var decoded: [String: CGImage?] = [:]
    nonisolated(unsafe) private static var appStamps: [String: AppFileStamp?] = [:]
    private struct Waiting {
        var anonymous: [() -> Void] = []
        var nodes: [ObjectIdentifier: () -> Void] = [:]
        mutating func add(_ ready: @escaping () -> Void, subscriber: ObjectIdentifier?) {
            if let subscriber { nodes[subscriber] = ready }
            else { anonymous.append(ready) }
        }
    }
    nonisolated(unsafe) private static var waiting: [String: Waiting] = [:]
    static let queue = DispatchQueue(label: "exact.atom-icons", qos: .userInitiated, attributes: .concurrent)

    /// `source`'s picture at most `pixels` on its longest side for a pill
    /// in `node`'s field, or nil while it is read (the field is restyled
    /// once it is) or when it cannot be.
    package static func image(_ source: String, pixels: Int, node: NodeView?) -> CGImage? {
        let session = node?.presenter?.session
        // A guest app's icon is a picture it carries, never one the app loaded (LLP 1217 D3)
        if session?.isGuest == true, !source.hasPrefix("data:"), !source.hasPrefix("symbol:") { return nil }
        return image(source, pixels: pixels, resolver: session?.app.resolver, log: { [weak session] in session?.log($0) }, subscriber: node.map(ObjectIdentifier.init)) { [weak node] in node?.restyleMarkup() }
    }

    /// `source`'s picture, or nil while it is read or when it cannot be;
    /// `ready` is called on main once it is read, and `log` with the reason
    /// when it cannot be.
    static func image(_ source: String, pixels: Int, resolver: AssetResolver?, log: @escaping (String) -> Void = { _ in },
                      subscriber: ObjectIdentifier? = nil, ready: @escaping () -> Void) -> CGImage? {
        let key = "\(pixels) \(source)"
        let isAppFile = source.hasPrefix("app:/")
        let stamp = isAppFile ? AppFiles.stamp(source) : nil
        lock.lock()
        if isAppFile, decoded[key] != nil, stamp == nil || appStamps[key] != stamp {
            decoded.removeValue(forKey: key)
            appStamps.removeValue(forKey: key)
        }
        if let known = decoded[key] { lock.unlock(); return known }
        if waiting[key] != nil { waiting[key]?.add(ready, subscriber: subscriber); lock.unlock(); return nil }
        // A `data:` URL is its own bytes; any other source is the app's to
        // resolve, asked again once its field is in a session.
        guard resolver != nil || source.hasPrefix("data:") else { lock.unlock(); return nil }
        var pending = Waiting()
        pending.add(ready, subscriber: subscriber)
        waiting[key] = pending
        lock.unlock()
        queue.async { read(key, source, pixels: max(1, pixels), resolver: resolver, log: log, attempt: 0) }
        return nil
    }

    /// Read `source` for `key` and tell its fields. A decode or a drawing
    /// that gives nothing from bytes it read is asked again after each of
    /// the image loader's delays (`ImageLink.declineDelays`), as a busy
    /// system can decline one; a file that is not there or a source that
    /// does not parse is not.
    private static func read(_ key: String, _ source: String, pixels: Int, resolver: AssetResolver?, log: @escaping (String) -> Void, attempt: Int) {
        let stampAtRead = source.hasPrefix("app:/") ? AppFiles.stamp(source) : nil
        var image: CGImage?, failure: Failure?
        do { image = try decode(source, pixels: pixels, resolver: resolver) } catch {
            failure = error as? Failure ?? .read(error)
        }
        let named = source.hasPrefix("data:") ? "a data: URL" : sourceWithoutQuery(source)
        if let failure, failure.declined, attempt < ImageLink.declineDelays.count {
            let delay = ImageLink.declineDelays[attempt]
            DispatchQueue.main.async { log("atom icon queued: \(named): \(failure); again in \(Int(delay * 1000)) ms") }
            queue.asyncAfter(deadline: .now() + delay) { read(key, source, pixels: pixels, resolver: resolver, log: log, attempt: attempt + 1) }
            return
        }
        lock.lock()
        decoded[key] = .some(image)
        if source.hasPrefix("app:/") { appStamps[key] = stampAtRead }
        let pending = waiting.removeValue(forKey: key)
        let readies = (pending?.anonymous ?? []) + Array(pending?.nodes.values ?? [:].values)
        lock.unlock()
        DispatchQueue.main.async {
            if let failure { log("atom icon refused: \(named): \(failure) (LLP 1045.000 D2)") }
            readies.forEach { $0() }
        }
    }

    /// Whether `source` at `pixels` was read and could not be: its pill
    /// keeps no room for it.
    package static func failed(_ source: String, pixels: Int) -> Bool {
        lock.lock(); defer { lock.unlock() }
        if case .some(.none) = decoded["\(pixels) \(source)"] { return true }
        return false
    }

    #if DEBUG
    /// Pending callbacks, read under the loader's lock by its tests.
    static func pendingCount(_ source: String, pixels: Int) -> Int {
        lock.lock(); defer { lock.unlock() }
        guard let pending = waiting["\(pixels) \(source)"] else { return 0 }
        return pending.anonymous.count + pending.nodes.count
    }
    #endif

    /// Forget every picture (a test's).
    package static func reset() { lock.lock(); decoded = [:]; appStamps = [:]; lock.unlock() }

    /// Why a picture cannot be drawn: the step that failed.
    enum Failure: Error, CustomStringConvertible {
        case data(limit: Int), read(Error), decode, svg(String), drawn
        /// Bytes it read gave no picture: a busy system can decline a decode.
        var declined: Bool {
            switch self {
            case .decode, .drawn: return true
            default: return false
            }
        }
        var description: String {
            switch self {
            case .data(let limit): return "a data: URL over \(limit) bytes or not one"
            case .read(let error): return "read: \(error)"
            case .decode: return "ImageIO decoded no picture"
            case .svg(let why): return "SVG: \(why)"
            case .drawn: return "its SVG scene drew no picture"
            }
        }
    }

    private static func decode(_ source: String, pixels: Int, resolver: AssetResolver?) throws -> CGImage {
        guard let readIcon = ImageLink.readIcon else { throw Failure.read(ImagesUnlinked()) }
        let bytes: Data, isSVG: Bool
        do { (bytes, isSVG) = try readIcon(source, resolver) } catch ImageLink.IconFailure.data(let limit) {
            throw Failure.data(limit: limit)
        } catch ImageLink.IconFailure.read(let error) { throw Failure.read(error) }
        if isSVG { return try svg(bytes, pixels: pixels) }
        guard let image = CGImageSourceCreateWithData(bytes as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
              let thumbnail = CGImageSourceCreateThumbnailAtIndex(image, 0, [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                                                             kCGImageSourceCreateThumbnailWithTransform: true,
                                                                             kCGImageSourceThumbnailMaxPixelSize: pixels] as CFDictionary)
        else { throw Failure.decode }
        return thumbnail
    }

    /// An SVG drawn into a square of `pixels`, its view box fitted as an
    /// `image` fits it at that size.
    private static func svg(_ bytes: Data, pixels: Int) throws -> CGImage {
        let side = Double(pixels)
        guard let documents = SvgLink.documents else { throw Failure.svg("SVG is not linked") }
        guard let (data, flags) = documents.scene(bytes, width: side, height: side) else { throw Failure.svg("no scene") }
        guard flags & 2 == 0 else { throw Failure.svg(String(decoding: data, as: UTF8.self)) }
        guard let spec = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw Failure.svg("its scene is not JSON") }
        let numbers = (spec["t"] as? [Any])?.compactMap { ($0 as? NSNumber)?.doubleValue } ?? []
        guard numbers.count == 6 else { throw Failure.svg("its scene has no transform") }
        let transform = CGAffineTransform(a: numbers[0], b: numbers[1], c: numbers[2], d: numbers[3], tx: numbers[4], ty: numbers[5])
        let render = {
            documents.draw(spec["els"] as? [Any] ?? [], rect: CGRect(x: 0, y: 0, width: side, height: side), width: pixels, height: pixels, scale: 1,
                           transform: transform, fonts: nil)?.makeImage()
        }
        // Text in it is drawn where the session's fonts are.
        guard let image = flags & 1 != 0 ? DispatchQueue.main.sync(execute: render) : render() else { throw Failure.drawn }
        return image
    }
}

/// An icon read where the composition has no images family; the roster
/// links it for any plan with an icon in text, so only an embedder that
/// left the product out sees this.
private struct ImagesUnlinked: Error, CustomStringConvertible {
    var description: String { "images are not linked" }
}
