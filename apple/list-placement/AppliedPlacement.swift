/// One list generation owns its input epoch and the total it has already
/// applied in each displacement run (LLP 1172.002.001 D2, D3).
@MainActor class AppliedPlacement {
  let generation: UInt32
  private(set) var epoch: UInt32 = 0
  private(set) var sequence: UInt32 = 0
  private var run: UInt32 = 0
  private var total = 0.0
  var gesture = false

  init(_ generation: UInt32) { self.generation = generation }

  /// A placement or a gesture can be queued behind a newer edit. Freeze its
  /// identity and cumulative total now. Sample the clip at delivery.
  struct Answer {
    let generation, epoch, sequence, run: UInt32
    let applied: Double
    let cancelled: Bool
  }

  var gestureAnswer: Answer {
    Answer(generation: generation, epoch: epoch, sequence: 0, run: 0, applied: 0, cancelled: false)
  }

  func remainder(_ row: ListPlacementRow) -> Double {
    Double(row.total) - (run == row.run ? total : 0)
  }

  func beginGesture(live: Bool = true) {
    epoch &+= 1
    gesture = live
  }

  /// Wait for core to process the final position before applying a live
  /// displacement. The edit can predate delivery by several scroll samples.
  func take(
    _ row: ListPlacementRow?, live: @autoclosure () -> Bool, leavingEnd: Bool = false
  ) -> (shift: Double, end: Bool, answer: Answer)? {
    guard let row, row.sequence > sequence else { return nil }
    let toEnd = row.kind == 0
    let stale = toEnd && row.input_epoch < epoch
    if !stale && live() { return nil }
    let cancelled = stale || (toEnd && leavingEnd)
    sequence = row.sequence
    var shift = 0.0
    if !toEnd {
      shift = remainder(row)
      (run, total) = (row.run, Double(row.total))
    }
    let answer = Answer(
      generation: generation, epoch: epoch, sequence: sequence, run: run,
      applied: total, cancelled: cancelled)
    return (shift, !cancelled && toEnd, answer)
  }
}
