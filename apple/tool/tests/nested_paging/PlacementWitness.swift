import UIKit

final class PlacementWitness {
  private enum Step { case enter, waitForList, resize, afterResize, ready }
  private var step = Step.enter
  private var frames = 0
  private(set) var sawLoading = false
  private(set) var resizeBefore: [Double] = []
  private(set) var resizeAfter: [Double] = []

  func prepare(_ host: SessionView, _ list: UIScrollView?, _ scenario: String) -> Bool {
    guard host.acknowledgement == nil, let window = host.window else { return false }
    func button(_ title: String) -> UIButton? {
      host.views.values.compactMap { $0 as? UIButton }.first {
        $0.window === window && ($0.configuration?.title ?? $0.title(for: .normal)) == title
      }
    }
    func position(_ list: UIScrollView) -> [Double] {
      let axis = mainAxis(list)
      return [axis.offset, axis.maximum]
    }
    frames += 1
    switch step {
    case .enter:
      if scenario == "push" || scenario == "tab" {
        guard let control = button(scenario == "push" ? "Open records" : "More") else {
          return false
        }
        control.sendActions(for: .touchUpInside)
      }
      step = .waitForList
    case .waitForList:
      if list == nil,
        host.views.values.compactMap({ $0 as? UILabel }).contains(where: {
          $0.window === window && !$0.isHidden
            && ["Waiting for records", "Loading records"].contains($0.text)
        })
      {
        sawLoading = true
      }
      guard let list, mainAxis(list).maximum > 250 else { return false }
      if scenario == "resize" {
        list.setContentOffset(
          CGPoint(x: 0, y: 250 - list.adjustedContentInset.top), animated: false)
        frames = 0
        step = .resize
      } else {
        step = .ready
      }
    case .resize:
      guard let list, frames >= 3, let summary = button("Small summary") else { return false }
      resizeBefore = position(list)
      summary.sendActions(for: .touchUpInside)
      frames = 0
      step = .afterResize
    case .afterResize:
      guard let list, frames >= 3, button("Tall summary") != nil else { return false }
      resizeAfter = position(list)
      step = .ready
    case .ready:
      return true
    }
    return false
  }
}
