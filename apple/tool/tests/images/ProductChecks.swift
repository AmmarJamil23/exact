import UIKit
final class WeakImage { weak var value: UIView?; init(_ value: UIView) {self.value=value} }

final class ImageMountProbe {
    private var views: [ObjectIdentifier: WeakImage] = [:]
    private var created = 0, retired = 0, demands = 0, cancelled = 0
    private var replacements: [[String: Any]] = []

    func configured(_ view: SceneImageView) {
        let key = ObjectIdentifier(view)
        if views[key]?.value !== view {
            views[key] = WeakImage(view)
            created += 1
        }
    }

    func removed(_ view: SceneImageView, cancelled: Bool) {
        views[ObjectIdentifier(view)] = nil
        retired += 1
        if cancelled { self.cancelled += 1 }
    }

    func requested(_ view: SceneImageView, from: CGSize, to: CGSize, replacing: Bool) {
        demands += 1
        if replacing {
            cancelled += 1
            replacements.append([
                "node": view.tag, "from": [from.width, from.height], "to": [to.width, to.height],
            ])
        }
    }

    func read(_ mounted: [SceneImageView], visible: [SceneImageView], elapsed: Double) -> [String: Any] {
        let reading: [String: Any] = [
            "created": created, "removed": retired, "demands": demands, "cancelled": cancelled,
            "replacements": replacements, "elapsedMs": elapsed, "mounted": urls(mounted),
            "visible": urls(visible),
        ]
        created = 0; retired = 0; demands = 0; cancelled = 0
        replacements.removeAll()
        return reading
    }

    private func urls(_ views: [SceneImageView]) -> [String] {
        views.compactMap { $0.readback()["source"] as? String }.sorted()
    }
}

final class ImageProductChecks {
    weak var host: SessionView?
    let mountProbe = CommandLine.arguments.contains("--image-mount") ? ImageMountProbe() : nil
    var firstMount: [String: Any] = [:]
    var mountStarted = CACurrentMediaTime()
    var firstMountRevision: UInt64?
    var stage = 0, attempts = 0
    var failures: [String] = []
    var identities: [UInt32: ObjectIdentifier] = [:]
    var retired: [WeakImage] = []
    var cached: [String: Any] = [:]
    var cacheProbe: ImageLoader?
    var cacheProbeFinished = false
    var schemaComparisons = 0
    var comparisons = 0, gridDecodedBytes = 0
    var gridResidentBytes: UInt64 = 0
    init(_ host: SessionView) { self.host = host; poll() }
    func action(_ label: String) {
        guard let host = host, let id = host.snapshot?.all.first(where: {host.snapshot?.name($0)==label}), let button = host.views[id] as? UIControl else {failures.append("missing-control-\(label)");return}
        button.sendActions(for: .touchUpInside)
    }
    func grid(_ host: SessionView) -> [(UInt32,SceneImageView)] {
        host.snapshot?.all.compactMap { id in
            guard let v=host.views[id] as? SceneImageView, v.bounds.size==CGSize(width:80,height:80), host.snapshot?.name(id) != "Failed" else {return nil}
            return (id,v)
        } ?? []
    }
    func poll() {
        DispatchQueue.main.asyncAfter(deadline:.now()+0.025) { [weak self] in self?.step() }
    }
  func step() {
    guard let host = host, let snapshot = host.snapshot else { return }
    if let mountProbe {
      checkMount(host, snapshot.header.revision, mountProbe)
      return
    }
    attempts += 1
    if attempts > 600 {
      failures.append("product-timeout-stage-\(stage): \(host.failure?.text ?? "")")
      finish()
      return
    }
    let rows = grid(host)
    switch stage {
    case 0:
      guard rows.count == 12,
        host.imageLoader.flights.keys.contains(where: { $0.path == "/slow" })
      else { return poll() }
      identities = Dictionary(uniqueKeysWithValues: rows.map { ($0.0, ObjectIdentifier($0.1)) })
      let probe = ImageLoader(decodedLimit: 1024)
      probe.seed = host.seed
      cacheProbe = probe
      let url = stringBytes { exact_images_snapshot_source(snapshot.raw, rows[0].0, $0) }
      probe.load(URL(string: url + "?cache-bound")!, pixels: CGSize(width: 80, height: 40), fit: 2)
      { [weak self] result in
        guard let self = self else { return }
        if case .failure(let error) = result {
          self.failures.append("cache-probe-load: \(error.localizedDescription)")
        }
        self.cacheProbeFinished = true
      }
      action("Repoint")
      stage = 1
    case 1:
      guard host.imageLoader.flights.isEmpty, rows.count == 12,
        rows.allSatisfy({ $0.1.image != nil }),
        let natural = snapshot.all.first(where: { snapshot.name($0) == "Natural" }),
        host.views[natural]?.bounds.size == CGSize(width: 40, height: 20)
      else { return poll() }
      compare(host, rows)
      action("Cache")
      stage = 2
    case 2:
      guard rows.count == 12, let ids = host.imageBatch["configured"] as? [UInt32],
        ids.count == 12
      else { return poll() }
      cached = host.imageBatch
      if Set(ids) != Set(identities.keys) { failures.append("cached-revision-wrong-photos") }
      for (id, _) in rows {
        let style: ExactSceneImageStyle? = snapshot.row(id, .imagestyle)
        if style?.light != 0xff00_00ff || style?.dark != 0xff00_00ff {
          failures.append("cached-tint")
        }
      }
      retired = rows.map { WeakImage($0.1) }
      action("Retire")
      stage = 3
    default:
      guard snapshot.all.allSatisfy({ identities[$0] == nil }) else { return poll() }
      if retired.contains(where: { $0.value != nil }) {
        failures.append("retired-image-view-leaked")
      }
      if host.views.keys.contains(where: { identities[$0] != nil }) {
        failures.append("retired-image-view-held")
      }
      guard cacheProbeFinished else { return poll() }
      if let probe = cacheProbe, probe.decodedBytes > probe.decodedLimit {
        failures.append("decoded-cache-bound")
      }
      finish()
      return
    }
    poll()
  }

    func checkMount(_ host: SessionView, _ revision: UInt64, _ probe: ImageMountProbe) {
        guard CACurrentMediaTime() - mountStarted < 15 else {
            writeMount(["error": "image list did not settle", "first": firstMount,
                        "refusal": host.failure?.text ?? ""])
            return
        }
        guard let scroll = host.views.values.compactMap({ $0 as? UIScrollView }).first,
              scroll.contentSize.height > scroll.bounds.height, host.presentationIsSettled else {
            poll(); return
        }
        let mounted = host.views.values.compactMap { $0 as? SceneImageView }
        let visible = mounted.filter { scroll.bounds.intersects($0.convert($0.bounds, to: scroll)) }
        guard visible.count == 10, mounted.allSatisfy({ $0.image?.cgImage?.width == 40 }),
              firstMountRevision != revision else {
            poll(); return
        }
        let row = probe.read(mounted, visible: visible, elapsed: (CACurrentMediaTime() - mountStarted) * 1000)
        if firstMount.isEmpty {
            firstMount = row
            firstMountRevision = revision
            mountStarted = CACurrentMediaTime()
            scroll.setContentOffset(
                CGPoint(x: scroll.contentOffset.x, y: scroll.contentOffset.y + scroll.bounds.height),
                animated: false)
            poll()
        } else {
            writeMount(["first": firstMount, "scroll": row])
        }
    }

    private func writeMount(_ report: [String: Any]) {
        let directory = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        try! JSONSerialization.data(withJSONObject: report, options: [.sortedKeys]).write(
            to: directory.appendingPathComponent("image-mount.json"), options: .atomic)
    }
    func compare(_ host: SessionView,_ rows:[(UInt32,SceneImageView)]) {
        let modes:[UIView.ContentMode]=[.scaleToFill,.scaleAspectFit,.scaleAspectFill,.center,.scaleAspectFit]
        let large=UIImage(contentsOfFile:Bundle.main.path(forResource:"reference-large",ofType:"png",inDirectory:"assets")!)!
        let small=UIImage(contentsOfFile:Bundle.main.path(forResource:"reference-small",ofType:"png",inDirectory:"assets")!)!
        for (index,row) in rows.enumerated() {
            let (id,view)=row
            if identities[id] != ObjectIdentifier(view) {failures.append("image-not-reused")}
            let reference=UIImageView(frame:CGRect(x:0,y:0,width:80,height:80))
            reference.image=index==11 ? small : large
            reference.contentMode=index<5 ? modes[index] : .scaleAspectFit
            reference.clipsToBounds=index==2 || index==3
            reference.isAccessibilityElement=index != 10
            reference.accessibilityTraits = .image; reference.accessibilityLabel=index==10 ? "" : "Photo \(index)"
            if view.contentMode != reference.contentMode || view.clipsToBounds != reference.clipsToBounds {failures.append("product-fit")}
            if view.isAccessibilityElement != reference.isAccessibilityElement || view.accessibilityLabel != reference.accessibilityLabel || (index != 10 && !view.accessibilityTraits.contains(.image)) {failures.append("product-accessibility")}
            for point in [CGPoint(x:40,y:5),CGPoint(x:40,y:40),CGPoint(x:5,y:40),CGPoint(x:75,y:40)] {
                if pixel(view,point) != pixel(reference,point) {failures.append("UIKit-pixel-\(index)")}
            }
            if index==11 && view.image?.cgImage?.width != 40 {failures.append("product-stale-reply")}
            comparisons += 1
        }
        var decoded: [ObjectIdentifier:Int] = [:]
        for (_,view) in rows { if let image=view.image,let cg=image.cgImage {decoded[ObjectIdentifier(image)]=cg.bytesPerRow*cg.height} }
        gridDecodedBytes=decoded.values.reduce(0,+); gridResidentBytes=residentBytes()
        if gridDecodedBytes > 32*1024*1024 {failures.append("decoded-grid-bound")}
        guard let snapshot=host.snapshot else{return}
        for (name,present,size) in [("Favourite",true,CGSize(width:40,height:40)),("Bundled",true,CGSize(width:80,height:40)),("Failed",false,CGSize(width:80,height:80))] {
            guard let id=snapshot.all.first(where:{snapshot.name($0)==name}), let v=host.views[id] as? SceneImageView else {failures.append("missing-\(name)");continue}
            if (v.image != nil) != present || v.bounds.size != size {failures.append("product-\(name)")}
            if name=="Favourite" && (v.image?.isSymbolImage != true || v.tintColor != .red) {failures.append("product-system-symbol")}
        }
    }
    func finish() {
        guard let host=host else{return}
        var unique:[ObjectIdentifier:Int]=[:]
        for view in host.views.values.compactMap({$0 as? SceneImageView}) {if let image=view.image,let cg=image.cgImage {unique[ObjectIdentifier(image)]=cg.bytesPerRow*cg.height}}
        let bytes=Array("{\"inspect\":true}".utf8)
        var turns=""
        if let session=host.session {turns=bytes.withUnsafeBufferPointer { b in stringBytes {exact_session_drive(session,b.baseAddress,b.count,$0)} }}
        schemaChecks()
        let report:[String:Any]=["failures":failures,"comparisons":comparisons,"schemaComparisons":schemaComparisons,"cached":cached,"decodedRetainedBytes":gridDecodedBytes,"residentBytes":gridResidentBytes,"decodedLimitBytes":host.imageLoader.decodedLimit,"cacheDecodedBytes":host.imageLoader.decodedBytes,"turns":turns,"refusal":host.failure?.text ?? "","images":host.views.values.compactMap {($0 as? SceneImageView)?.readback()}]
        let document=FileManager.default.urls(for:.documentDirectory,in:.userDomainMask)[0].appendingPathComponent("image-product.json")
        try! JSONSerialization.data(withJSONObject:report,options:[.sortedKeys]).write(to:document)
    }
    func schemaChecks() {
        let url=Bundle.main.url(forResource:"image-schema",withExtension:"json",subdirectory:"assets")!
        let cases=try! JSONSerialization.jsonObject(with:Data(contentsOf:url)) as! [[String:Any]]
        for dark in [false,true] {
        let mounted=SessionView(frame:CGRect(x:0,y:0,width:100,height:100),holding:Snapshot())
        host?.addSubview(mounted)
        mounted.overrideUserInterfaceStyle=dark ? .dark : .light
        mounted.layoutIfNeeded()
        if mounted.traitCollection.userInterfaceStyle != (dark ? .dark : .light) {failures.append("image-schema-traits")}
        for test in cases {
            let bytes=try! JSONSerialization.data(withJSONObject:test["revision"]!)
            let raw=bytes.withUnsafeBytes { exact_revision_fixture($0.bindMemory(to:UInt8.self).baseAddress,$0.count) }!
            do {try mounted.apply(Revision(raw))} catch {failures.append("image-schema-refused");continue}
            guard let snapshot=mounted.snapshot, let node=snapshot.node(1), let actual=mounted.views[1] as? SceneImageView else {failures.append("image-schema-class");continue}
            let source:ExactSceneImageSource?=snapshot.row(1,.imagesource)
            let style:ExactSceneImageStyle?=snapshot.row(1,.imagestyle)
            let reference=UIImageView(frame:node.frame)
            let fit=style?.fit ?? 0
            switch fit {case 2:reference.contentMode = .scaleAspectFit;case 3:reference.contentMode = .scaleAspectFill;case 4:reference.contentMode = .center;default:reference.contentMode = .scaleToFill}
            reference.clipsToBounds=fit==3 || fit==4
            if actual.frame != reference.frame || actual.contentMode != reference.contentMode || actual.clipsToBounds != reference.clipsToBounds {failures.append("image-schema-frame-fit")}
            let label=snapshot.name(1)
            if actual.isAccessibilityElement != !label.isEmpty || actual.accessibilityLabel != label {failures.append("image-schema-label")}
            if let source=source {
                let value=stringBytes {exact_images_snapshot_source(snapshot.raw,1,$0)}
                let read=actual.readback()
                if read["source"] as? String != value || read["kind"] as? UInt32 != source.kind {failures.append("image-schema-source")}
                if source.kind==2 {
                    reference.image=UIImage(systemName:value)
                    if style?.tint==1 {let n=dark ? style!.dark : style!.light;reference.tintColor=UIColor(red:CGFloat(n>>24&255)/255,green:CGFloat(n>>16&255)/255,blue:CGFloat(n>>8&255)/255,alpha:CGFloat(n&255)/255)}
                    if actual.tintColor != reference.tintColor {failures.append("image-schema-tint")}
                }
            } else if actual.image != nil {failures.append("image-schema-source-removal")}
            schemaComparisons += 1
        }
        mounted.dispose(); mounted.removeFromSuperview()
        }
        if schemaComparisons < 44 {failures.append("image-schema-accepted-floor")}
    }
    func pixel(_ view:UIView,_ point:CGPoint)->[Int] {
        let format=UIGraphicsImageRendererFormat();format.scale=1
        let image=UIGraphicsImageRenderer(size:view.bounds.size,format:format).image {ctx in UIColor.white.setFill();ctx.fill(view.bounds);view.layer.render(in:ctx.cgContext)}
        let data=image.cgImage!.dataProvider!.data!;let pixels=CFDataGetBytePtr(data)!,at=Int(point.y)*image.cgImage!.bytesPerRow+Int(point.x)*4
        return (0..<4).map {Int(pixels[at+$0])}
    }
}

func residentBytes() -> UInt64 {
    var info = mach_task_basic_info(), count = mach_msg_type_number_t(MemoryLayout<mach_task_basic_info>.size / MemoryLayout<integer_t>.size)
    let result = withUnsafeMutablePointer(to: &info) { ptr in
        ptr.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(MACH_TASK_BASIC_INFO), $0, &count) }
    }
    precondition(result == KERN_SUCCESS)
    return info.resident_size
}
