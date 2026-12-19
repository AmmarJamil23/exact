import Dispatch
import Foundation
import ObjectiveC

/// Session-owned off-main-thread host for the opt-in `ibex3` app carrier (`LLP 1208` S1, E8, P12).
public final class IbexCarrierHost: @unchecked Sendable {
  private final class AssociationKey: Sendable {}
  private static let token = AssociationKey()
  private let queue = DispatchQueue(label: "Exact IbexCarrier")
  private var raw: UnsafeMutableRawPointer?

  private static func assocKey() -> UnsafeRawPointer {
    UnsafeRawPointer(Unmanaged.passUnretained(token).toOpaque())
  }

  public static func attached(to owner: AnyObject) -> IbexCarrierHost? {
    objc_getAssociatedObject(owner, assocKey()) as? IbexCarrierHost
  }

  public static func attach(_ carrier: IbexCarrierHost?, to owner: AnyObject) {
    if let existing = attached(to: owner), existing !== carrier { existing.close() }
    objc_setAssociatedObject(owner, assocKey(), carrier, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  public static func detach(from owner: AnyObject) {
    guard let host = attached(to: owner) else { return }
    host.close()
    objc_setAssociatedObject(owner, assocKey(), nil, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
  }

  public func pumpSession(_ session: UnsafeMutableRawPointer?) -> Bool {
    guard let session else { return false }
    return queue.sync {
      guard let handle = raw else { return false }
      return exact_ibex_carrier_pump_session(session, handle)
    }
  }

  public init(plan: Data, ibc: Data) {
    raw = Self.open(plan, ibc)
  }

  private static func open(_ plan: Data, _ ibc: Data) -> UnsafeMutableRawPointer? {
    plan.withUnsafeBytes { p in
      ibc.withUnsafeBytes { b in
        exact_ibex_carrier_create(
          p.bindMemory(to: UInt8.self).baseAddress,
          p.count,
          b.bindMemory(to: UInt8.self).baseAddress,
          b.count
        )
      }
    }
  }

  public static func loadBundled(plan: Data) -> IbexCarrierHost? {
    guard let url = Bundle.main.url(forResource: "app", withExtension: "ibc"),
      let ibc = try? Data(contentsOf: url)
    else { return nil }
    return IbexCarrierHost(plan: plan, ibc: ibc)
  }

  /// A rollback must retire the old handle before opening the recovered generation.
  public func reload(plan: Data, ibc: Data) {
    queue.sync {
      releaseHandle()
      raw = Self.open(plan, ibc)
    }
  }

  public func callSync(_ source: String, args: Data) throws -> Data {
    try queue.sync { try invoke(source, args: args) }
  }

  public func call(
    _ source: String,
    args: Data,
    completion: @escaping @Sendable (Result<Data, Error>) -> Void
  ) {
    queue.async { [self] in
      let outcome = Result { try invoke(source, args: args) }
      DispatchQueue.main.async { completion(outcome) }
    }
  }

  private func releaseHandle() {
    guard let handle = raw else { return }
    raw = nil
    exact_ibex_carrier_free(handle)
  }

  public func close() {
    queue.sync { releaseHandle() }
  }

  deinit { close() }

  private func failure(_ code: Int, _ message: String) -> NSError {
    NSError(domain: "ExactIbexCarrier", code: code, userInfo: [NSLocalizedDescriptionKey: message])
  }

  private func invoke(_ source: String, args: Data) throws -> Data {
    guard let handle = raw else { throw failure(1, "ibex carrier is closed") }
    var outPtr: UnsafePointer<UInt8>?
    var outLen = 0
    var srcCopy = source
    let ok = srcCopy.withUTF8 { src -> Bool in
      args.withUnsafeBytes { argBuf in
        exact_ibex_carrier_call(
          handle,
          src.baseAddress,
          src.count,
          argBuf.bindMemory(to: UInt8.self).baseAddress,
          argBuf.count,
          &outPtr,
          &outLen
        )
      }
    }
    if ok {
      if let outPtr, outLen > 0 { return Data(bytes: outPtr, count: outLen) }
      return Data()
    }
    var errLen = 0
    let errPtr = exact_ibex_carrier_error(handle, &errLen)
    let msg =
      errPtr.map { String(decoding: UnsafeBufferPointer(start: $0, count: errLen), as: UTF8.self) }
      ?? "ibex carrier call failed"
    throw failure(2, msg)
  }
}
