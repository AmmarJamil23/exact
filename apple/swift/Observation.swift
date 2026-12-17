import UIKit

func rect(_ r: CGRect) -> [Double] {
  guard !r.isNull else { return [0.0, 0.0, 0.0, 0.0] }
  return [r.minX, r.minY, r.width, r.height].map { $0.isFinite ? Double($0) : 0.0 }
}
