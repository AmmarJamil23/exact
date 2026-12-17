import UIKit

extension SessionView {
  #if !APPEARANCE
    var layers: [UInt32: CALayer] { [:] }
  #endif
  func observation() -> [String: Any] {
    let nodes = (snapshot?.nodes ?? []).map { n in
      var row = observedNode(views[n.node], layers[n.node])
      row["node"] = n.node
      row["generation"] = n.generation
      row["sceneFrame"] = rect(n.frame)
      row["why"] = NSNull()
      #if DEVELOPMENT
        if let session = session,
          let bytes = try? JSONSerialization.data(withJSONObject: ["site": n.node])
        {
          let text = bytes.withUnsafeBytes { b in
            stringBytes {
              exact_session_drive(session, b.bindMemory(to: UInt8.self).baseAddress, b.count, $0)
            }
          }
          row["why"] = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) ?? NSNull()
        }
      #endif
      return row
    }
    return [
      "session": identity, "revision": snapshot?.header.revision ?? 0,
      "generation": snapshot?.header.generation ?? 0, "nodes": nodes,
      "viewport": rect(frame), "refusal": failure?.text ?? "",
    ]
  }
}
