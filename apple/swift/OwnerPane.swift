import UIKit

@inline(__always) func applyControllerMinimum(
  _: some UIView, _: UInt32, _: UIViewController
) -> Bool { false }

@MainActor
class OwnerPane: UIViewController {
  var isSearchResult: Bool { false }
  weak var host: SessionView?
  var node: UInt32
  var generation: UInt32
  private let mountedParent: @MainActor (SessionView, UInt32) -> UIView?
  private var pending = false

  init(
    _ host: SessionView, _ id: UInt32, _ generation: UInt32,
    _ mountedParent: @escaping @MainActor (SessionView, UInt32) -> UIView?
  ) {
    self.mountedParent = mountedParent
    self.host = host
    self.node = id
    self.generation = generation
    super.init(nibName: nil, bundle: nil)
  }

  required init?(coder: NSCoder) { nil }

  override func loadView() {
    view = UIView()
    view.clipsToBounds = true
    view.backgroundColor = .systemBackground
    if isSearchResult { view.isHidden = true }
    watchOwnerEdge(view) { [weak self] in self?.report() }
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    report()
  }

  override func viewSafeAreaInsetsDidChange() {
    super.viewSafeAreaInsetsDidChange()
    report()
  }

  override func viewLayoutMarginsDidChange() {
    super.viewLayoutMarginsDidChange()
    report()
  }

  override func viewDidAppear(_ animated: Bool) {
    super.viewDidAppear(animated)
    if !isSearchResult { report() }
  }

  // UIKit can change bounds and insets in the same layout pass.
  func report() {
    guard !pending, !isSearchResult || node != 0, viewIfLoaded?.window != nil else { return }
    pending = true
    DispatchQueue.main.async { [weak self] in
      guard let self else { return }
      self.pending = false
      guard let host = self.host, let session = host.session,
        self.view.window != nil, host.snapshot?.node(self.node)?.generation == self.generation,
        self.mountedParent(host, self.node) === self.view
      else { return }
      host.reportContentOwner(
        self.view, rect: self.view.safeAreaLayoutGuide.layoutFrame,
        node: self.node, generation: self.generation, session: session)
    }
  }

  func releaseOwner() {
    let id = ExactContentOwnerId(node: node, generation: generation)
    DispatchQueue.main.async { [weak host, mountedParent] in
      guard let host, let session = host.session,
        host.snapshot?.node(id.node)?.generation == id.generation,
        mountedParent(host, id.node) == nil
      else { return }
      if exact_session_update_owner(session, id, nil) > 0 { host.take() }
    }
  }
}
