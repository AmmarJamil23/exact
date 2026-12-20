import UIKit

// Only ports named by a reader bind to a host. UIKit can adjust the inset
// between scene publications, including during a navigation bar transition.
class GeometryScroll: GeometryScrollBase {
  fileprivate weak var geometryHost: SessionView?
  fileprivate var geometryFields: UInt8 = 0
  fileprivate var readerRevision: UInt64 = 0
  private var pendingSample = false
  fileprivate var reported: ExactScrollMeasurement?

  // UIKit moves the frame guide with the bounds. A size-only reader should
  // not send a report for every change in content offset.
  private func guides(_ sample: inout ExactScrollMeasurement) {
    func rect(_ r: CGRect) -> ExactSegmentRect {
      ExactSegmentRect(
        x: Float(r.origin.x), y: Float(r.origin.y),
        width: Float(r.width), height: Float(r.height))
    }
    var frame = CGRect.zero
    var content = CGRect.zero
    if geometryFields & 2 != 0 {
      frame = frameLayoutGuide.layoutFrame
      if frame.size == .zero && bounds.size != .zero {
        frame = CGRect(origin: .zero, size: bounds.size)
      }
      if geometryFields & 8 == 0 { frame.origin.x = 0 }
      if geometryFields & 16 == 0 { frame.origin.y = 0 }
    }
    if geometryFields & 4 != 0 {
      content = contentLayoutGuide.layoutFrame
      // With manual content sizing UIKit can leave the guide unallocated.
      if content.size == .zero && contentSize != .zero {
        content = CGRect(origin: .zero, size: contentSize)
      }
    }
    sample.frame = rect(frame)
    sample.content = rect(content)
  }

  private func sameGuides(_ a: ExactScrollMeasurement, _ b: ExactScrollMeasurement) -> Bool {
    func same(_ a: ExactSegmentRect, _ b: ExactSegmentRect) -> Bool {
      a.x == b.x && a.y == b.y && a.width == b.width && a.height == b.height
    }
    return same(a.frame, b.frame) && same(a.content, b.content)
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    if geometryFields & 6 != 0, let reported { requestSample(checking: reported) }
  }

  override func adjustedContentInsetDidChange() {
    super.adjustedContentInsetDidChange()
    if geometryFields & 1 != 0 { requestSample() }
  }

  override func didMoveToWindow() {
    super.didMoveToWindow()
    requestSample()
  }

  // A reader can disappear while its scroll view stays mounted.
  private var readerHost: SessionView? {
    guard let host = geometryHost, host.acknowledgement == nil,
      host.snapshot?.header.revision == readerRevision
    else { return nil }
    return host
  }

  private func requestSample(checking previous: ExactScrollMeasurement? = nil) {
    guard !pendingSample, let host = readerHost else { return }
    if let previous {
      var current = ExactScrollMeasurement()
      guides(&current)
      if sameGuides(previous, current) { return }
    }
    guard let node = UInt32(exactly: tag), let generation = host.snapshot?.node(node)?.generation
    else { return }
    pendingSample = true
    DispatchQueue.main.async { [weak self, weak host] in
      guard let self else { return }
      self.pendingSample = false
      guard let host, self.readerHost === host,
        host.views[node] === self, host.snapshot?.node(node)?.generation == generation
      else { return }
      if self.report(host, ExactContentOwnerId(node: node, generation: generation)) {
        host.take()
      }
    }
  }

  fileprivate func report(_ host: SessionView, _ id: ExactContentOwnerId) -> Bool {
    guard let session = host.session, let revision = host.snapshot?.header.revision else {
      return false
    }
    guard window != nil else {
      guard reported != nil else { return false }
      let result = exact_session_update_scroll_geometry(session, revision, id, nil)
      if result >= 0 { reported = nil }
      return result > 0
    }
    var sample = ExactScrollMeasurement()
    if geometryFields & 1 != 0 {
      let edges = adjustedContentInset
      sample.adjusted = ExactSafeAreaInsets(
        top: Float(edges.top), right: Float(edges.right), bottom: Float(edges.bottom),
        left: Float(edges.left))
    }
    if geometryFields & 6 != 0 { guides(&sample) }
    if let reported, sameGuides(reported, sample) {
      let a = reported.adjusted
      let b = sample.adjusted
      if a.top == b.top && a.right == b.right && a.bottom == b.bottom && a.left == b.left {
        return false
      }
    }
    let result = exact_session_update_scroll_geometry(session, revision, id, &sample)
    if result >= 0 { reported = sample }
    return result > 0
  }
}

// The acknowledgement already schedules a take. Sample once after layout,
// including first mounts and readers that changed targets.
@MainActor func sampleScrollGeometry(_ host: SessionView) {
  guard let session = host.session, let snapshot = host.snapshot else { return }
  var cursor = 0
  var id = ExactContentOwnerId()
  while true {
    var fields: UInt8 = 0
    var prior = ExactScrollMeasurement()
    let target = exact_session_next_scroll_sample(session, &cursor, &id, &fields, &prior)
    guard target != 0 else { break }
    guard let port = host.views[id.node] as? GeometryScroll,
      snapshot.node(id.node)?.generation == id.generation
    else { continue }
    port.geometryHost = host
    port.readerRevision = snapshot.header.revision
    port.geometryFields = fields
    port.reported = target == 2 ? prior : nil
    _ = port.report(host, id)
  }
}
