func checkDeliveryViews(_ host: UnsafeMutableRawPointer) {
  exact_delivery_set_view_check(host) { bytes, count in
    guard let refusal = deliverySessionRefusal(bytes, count) else { return true }
    NSLog("ExactDelivery: session refused the update: %@", refusal)
    return false
  }
}

func deliverySessionRefusal(_ plan: Data) -> String? {
  plan.withUnsafeBytes {
    deliverySessionRefusal($0.bindMemory(to: UInt8.self).baseAddress, $0.count)
  }
}

// Defer opening the root so admission never runs the app's launch actions.
private func deliverySessionRefusal(_ bytes: UnsafePointer<UInt8>?, _ count: Int) -> String? {
  let session = createAppSession(bytes, count, 1, 1, 1, 17, false)
  guard let session else { return "session creation failed" }
  defer { exact_session_free(session) }
  let error = stringBytes { exact_session_error(session, $0) }
  return error.isEmpty ? nil : error
}
