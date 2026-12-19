import CoreGraphics
import Foundation
import os

/// Atomic cancellation token shared between main and one queued off-main raster job (`P12`).
final class RasterCancelToken: @unchecked Sendable {
  private let cancelled = OSAllocatedUnfairLock(initialState: false)
  func cancel() { cancelled.withLock { $0 = true } }
  var isCancelled: Bool { cancelled.withLock { $0 } }
}

/// Admitted static node kinds for off-main list-row rasterization (LLP 1238.000 D1).
public enum RowRasterNodeKind: UInt8, Sendable {
  case box = 0
  case text = 1
  case disqualified = 255
}

/// Fail-closed eligibility input captured from one committed scene node.
public struct RowRasterEligibilityInput: Sendable {
  public let kind: RowRasterNodeKind
  public let hasDisqualifyingFlag: Bool
  public let hasDisqualifyingSideTable: Bool
  public let hasUnsupportedPaintOrTypography: Bool

  public init(
    kind: RowRasterNodeKind,
    hasDisqualifyingFlag: Bool = false,
    hasDisqualifyingSideTable: Bool = false,
    hasUnsupportedPaintOrTypography: Bool = false
  ) {
    self.kind = kind
    self.hasDisqualifyingFlag = hasDisqualifyingFlag
    self.hasDisqualifyingSideTable = hasDisqualifyingSideTable
    self.hasUnsupportedPaintOrTypography = hasUnsupportedPaintOrTypography
  }
}

/// Closed allow-list classifier: admits only non-interactive `.box` and `.text` subtrees.
public enum RowRasterEligibility {
  public static func isEligible(_ nodes: [RowRasterEligibilityInput]) -> Bool {
    !nodes.isEmpty
      && nodes.allSatisfy {
        ($0.kind == .box || $0.kind == .text) && !$0.hasDisqualifyingFlag
          && !$0.hasDisqualifyingSideTable && !$0.hasUnsupportedPaintOrTypography
      }
  }
}

/// Content + paint-environment key decoupled from unrelated global scene revisions (P1).
public struct RowRasterKey: Hashable, Sendable {
  public let contentDigest: UInt64
  public let envEpoch: UInt64
  public let widthPx: Int32
  public let heightPx: Int32

  public init(contentDigest: UInt64, envEpoch: UInt64, widthPx: Int32, heightPx: Int32) {
    self.contentDigest = contentDigest
    self.envEpoch = envEpoch
    self.widthPx = widthPx
    self.heightPx = heightPx
  }

  /// Checked 16-byte aligned RGBA8 backing size (`align16(widthPx * 4) * heightPx`).
  public var alignedByteCount: Int? {
    guard widthPx > 0, heightPx > 0 else { return nil }
    let (rawStride, mulOverflow) = Int(widthPx).multipliedReportingOverflow(by: 4)
    guard !mulOverflow, rawStride > 0 else { return nil }
    let (alignedPlus, addOverflow) = rawStride.addingReportingOverflow(15)
    guard !addOverflow else { return nil }
    let bytesPerRow = alignedPlus & ~15
    let (total, totalOverflow) = bytesPerRow.multipliedReportingOverflow(by: Int(heightPx))
    guard !totalOverflow, total > 0 else { return nil }
    return total
  }
}

/// Host-local presentation stamp validating off-main completions (zero runner capability minting).
public struct RowRasterStamp: Equatable, Sendable {
  public let sessionId: UInt64
  public let ownerEpoch: UInt64
  public let jobId: UInt64
  public let node: UInt32
  public let nodeGeneration: UInt32
  public let key: RowRasterKey

  public init(
    sessionId: UInt64,
    ownerEpoch: UInt64,
    jobId: UInt64,
    node: UInt32,
    nodeGeneration: UInt32,
    key: RowRasterKey
  ) {
    self.sessionId = sessionId
    self.ownerEpoch = ownerEpoch
    self.jobId = jobId
    self.node = node
    self.nodeGeneration = nodeGeneration
    self.key = key
  }
}

/// Outcome of attempting to reserve bytes for an off-main raster job.
public enum RowRasterAdmission: Equatable, Sendable {
  case admitted(RowRasterStamp)
  case hitCached
  case alreadyInFlight
  case refusedOversized
  case refusedBudgetDuringScroll
  case refusedPinnedBudget
}

/// Session-owned, byte-budgeted presentation shelf (P12, LLP 1172.002 E10, LLP 1238.000 D2).
public final class RowRasterShelf {
  public let sessionId: UInt64
  public let maxBytes: Int
  public private(set) var ownerEpoch: UInt64 = 1
  public private(set) var envEpoch: UInt64 = 1
  public private(set) var reservedBytes: Int = 0
  public private(set) var residentBytes: Int = 0
  public var isScrolling: Bool = false

  private struct Slot {
    var key: RowRasterKey
    var image: CGImage?
    var bytes: Int
    var prev: Int
    var next: Int
    var pinCount: Int
  }

  private struct InFlightEntry {
    let stamp: RowRasterStamp
    let bytes: Int
    var cancelled: Bool
  }

  private var nextJobId: UInt64 = 0
  private var slots: [Slot] = []
  private var freeSlots: [Int] = []
  private var keyToSlot: [RowRasterKey: Int] = [:]
  private var lruHead: Int = -1
  private var lruTail: Int = -1
  private var inFlight: [UInt64: InFlightEntry] = [:]
  private var activeInFlightKeys: [RowRasterKey: UInt64] = [:]
  private var pinnedKeys: [RowRasterKey: Int] = [:]

  public init(sessionId: UInt64, maxBytes: Int = 16 * 1024 * 1024) {
    self.sessionId = sessionId
    self.maxBytes = max(0, maxBytes)
  }

  public var totalChargedBytes: Int { reservedBytes + residentBytes }
  public var cachedCount: Int { keyToSlot.count }
  public var inFlightCount: Int { inFlight.count }

  public func cachedImage(for key: RowRasterKey) -> CGImage? {
    guard let idx = keyToSlot[key], let image = slots[idx].image else { return nil }
    moveToTail(idx)
    return image
  }

  public func pin(_ key: RowRasterKey) {
    let next = (pinnedKeys[key] ?? 0) + 1
    pinnedKeys[key] = next
    if let idx = keyToSlot[key] { slots[idx].pinCount = next }
  }

  public func unpin(_ key: RowRasterKey) {
    guard let count = pinnedKeys[key] else { return }
    let next = count - 1
    if next <= 0 {
      pinnedKeys.removeValue(forKey: key)
    } else {
      pinnedKeys[key] = next
    }
    if let idx = keyToSlot[key] { slots[idx].pinCount = max(0, next) }
  }

  public func advanceEnvironmentEpoch() {
    envEpoch &+= 1
    cancelAllInFlight()
  }

  public func reserve(node: UInt32, nodeGeneration: UInt32, key: RowRasterKey) -> RowRasterAdmission
  {
    if cachedImage(for: key) != nil { return .hitCached }
    if activeInFlightKeys[key] != nil {
      return .alreadyInFlight
    }
    guard let bytes = key.alignedByteCount, bytes <= maxBytes else {
      return .refusedOversized
    }
    if bytes > maxBytes - totalChargedBytes {
      if isScrolling {
        // LLP 1172.002 E10: zero ordinary eviction while scrolling.
        return .refusedBudgetDuringScroll
      }
      if !evictUnpinnedToFit(neededBytes: bytes) {
        return .refusedPinnedBudget
      }
    }
    nextJobId &+= 1
    let stamp = RowRasterStamp(
      sessionId: sessionId, ownerEpoch: ownerEpoch, jobId: nextJobId,
      node: node, nodeGeneration: nodeGeneration, key: key)
    inFlight[stamp.jobId] = InFlightEntry(stamp: stamp, bytes: bytes, cancelled: false)
    activeInFlightKeys[key] = stamp.jobId
    reservedBytes += bytes
    return .admitted(stamp)
  }

  /// Marks an in-flight job cancelled without releasing `reservedBytes` early; bytes stay
  /// charged until `finishWorker` confirms the worker dropped its backing store.
  public func markCancelled(jobId: UInt64) {
    guard let idx = inFlight.index(forKey: jobId) else { return }
    inFlight.values[idx].cancelled = true
    let key = inFlight.values[idx].stamp.key
    if activeInFlightKeys[key] == jobId {
      activeInFlightKeys.removeValue(forKey: key)
    }
  }

  /// Called exactly once when the worker finishes and releases its `CGContext`.
  /// Returns `true` iff `image` was admitted to the resident shelf and matches current state.
  @discardableResult
  public func finishWorker(
    stamp: RowRasterStamp,
    image: CGImage?,
    currentNodeGeneration: UInt32?
  ) -> Bool {
    guard let entry = inFlight.removeValue(forKey: stamp.jobId) else {
      return false
    }
    if activeInFlightKeys[stamp.key] == stamp.jobId {
      activeInFlightKeys.removeValue(forKey: stamp.key)
    }
    reservedBytes -= entry.bytes
    guard !entry.cancelled,
      stamp.sessionId == sessionId,
      stamp.ownerEpoch == ownerEpoch,
      stamp.key.envEpoch == envEpoch,
      currentNodeGeneration == stamp.nodeGeneration,
      let image
    else {
      return false
    }
    insertResident(key: stamp.key, image: image, bytes: entry.bytes)
    return true
  }

  /// Purges off-screen (unpinned) cached tiles on OS memory warning and compacts backing storage.
  public func handleMemoryWarning() {
    evictUnpinned { false }
    guard !keyToSlot.isEmpty, !freeSlots.isEmpty else { return }
    var kept: [Slot] = []
    kept.reserveCapacity(keyToSlot.count)
    var keptMap = [RowRasterKey: Int](minimumCapacity: keyToSlot.count)
    var idx = lruHead
    while idx != -1 {
      var s = slots[idx]
      idx = s.next
      let i = kept.count
      s.prev = i - 1
      s.next = -1
      if i > 0 { kept[i - 1].next = i }
      kept.append(s)
      keptMap[s.key] = i
    }
    slots = kept
    freeSlots.removeAll(keepingCapacity: false)
    keyToSlot = keptMap
    lruHead = 0
    lruTail = kept.count - 1
  }

  /// Explicitly reclaims unpinned LRU tiles so sustained high-velocity scrolling never stalls
  /// back to main-thread `UILabel` creation after filling the shelf budget (`LLP 1250.002`).
  public func trimUnpinnedForRefill(neededBytes: Int) {
    _ = evictUnpinnedToFit(neededBytes: max(0, neededBytes))
  }

  /// Stores a synchronously rendered tile into the resident shelf under the byte budget so
  /// direction reversals (`+96k -> -96k`) hit cache instead of re-rasterizing on main.
  public func storeRendered(key: RowRasterKey, image: CGImage) {
    guard keyToSlot[key] == nil, let bytes = key.alignedByteCount, bytes <= maxBytes else { return }
    if bytes > maxBytes - totalChargedBytes {
      guard evictUnpinnedToFit(neededBytes: bytes) else { return }
    }
    insertResident(key: key, image: image, bytes: bytes)
  }

  /// Reclaims unpinned LRU tiles while resting (no-op while scrolling, LLP 1172.002 E10).
  public func trimRestingTo(targetBytes: Int) {
    guard !isScrolling else { return }
    let goal = max(0, targetBytes)
    guard residentBytes > goal else { return }
    evictUnpinned { residentBytes <= goal }
  }

  /// Invalidates all jobs and clears resident tiles on session teardown.
  public func teardown() {
    ownerEpoch &+= 1
    cancelAllInFlight()
    clearResident()
    pinnedKeys.removeAll(keepingCapacity: false)
  }

  private func cancelAllInFlight() {
    activeInFlightKeys.removeAll()
    for idx in inFlight.indices {
      inFlight.values[idx].cancelled = true
    }
  }

  private func clearResident() {
    slots.removeAll(keepingCapacity: false)
    freeSlots.removeAll(keepingCapacity: false)
    keyToSlot.removeAll(keepingCapacity: false)
    lruHead = -1
    lruTail = -1
    residentBytes = 0
  }

  private func unlink(_ idx: Int) {
    let p = slots[idx].prev
    let n = slots[idx].next
    if p != -1 { slots[p].next = n } else { lruHead = n }
    if n != -1 { slots[n].prev = p } else { lruTail = p }
    slots[idx].prev = -1
    slots[idx].next = -1
  }

  private func appendToTail(_ idx: Int) {
    slots[idx].prev = lruTail
    slots[idx].next = -1
    if lruTail != -1 { slots[lruTail].next = idx } else { lruHead = idx }
    lruTail = idx
  }

  private func moveToTail(_ idx: Int) {
    guard idx != lruTail else { return }
    unlink(idx)
    appendToTail(idx)
  }

  private func insertResident(key: RowRasterKey, image: CGImage, bytes: Int) {
    if let existing = keyToSlot[key] {
      residentBytes -= slots[existing].bytes
      slots[existing].image = image
      slots[existing].bytes = bytes
      residentBytes += bytes
      moveToTail(existing)
      return
    }
    let pins = pinnedKeys[key] ?? 0
    let entry = Slot(key: key, image: image, bytes: bytes, prev: -1, next: -1, pinCount: pins)
    let idx: Int
    if let reused = freeSlots.popLast() {
      idx = reused
      slots[idx] = entry
    } else {
      idx = slots.count
      slots.append(entry)
    }
    keyToSlot[key] = idx
    appendToTail(idx)
    residentBytes += bytes
  }

  private func evictUnpinned(until satisfied: () -> Bool) {
    var idx = lruHead
    while idx != -1 && !satisfied() {
      let next = slots[idx].next
      if slots[idx].pinCount == 0 {
        unlink(idx)
        keyToSlot.removeValue(forKey: slots[idx].key)
        residentBytes -= slots[idx].bytes
        slots[idx].image = nil
        slots[idx].bytes = 0
        freeSlots.append(idx)
      }
      idx = next
    }
    if keyToSlot.isEmpty { clearResident() }
  }

  private func evictUnpinnedToFit(neededBytes: Int) -> Bool {
    let target = maxBytes - neededBytes
    evictUnpinned { totalChargedBytes <= target }
    return totalChargedBytes <= target
  }
}
