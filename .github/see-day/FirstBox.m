// Observe the signed release. Ask separate UIKit controls for their sizes only
// after the visit. The observer never asks the product's picker to lay out.
#import <UIKit/UIKit.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>
#import <limits.h>
#import <fcntl.h>
#import <unistd.h>

static NSMutableArray *events, *faces;
static NSMapTable<UIButton *, NSNumber *> *buttons;
static NSMutableArray<UITraitCollection *> *traits;
static NSMutableDictionary *lastCommit;
static __weak UIWindow *borrower;
static NSUInteger ordinal, visit;
static BOOL saving;
static dispatch_source_t endOfVisit;

static NSArray *xy(CGPoint p) { return @[@(p.x), @(p.y)]; }
static NSArray *box(CGRect r) {
  return @[@(r.origin.x), @(r.origin.y), @(r.size.width), @(r.size.height)];
}
static void need(BOOL good, NSString *what) {
  if (!good) {
    NSLog(@"Could not observe %@", what);
    abort();
  }
}
static NSNumber *indexOf(NSMutableArray *list, id value) {
  NSUInteger n = [list indexOfObject:value];
  if (n == NSNotFound) {
    n = list.count;
    [list addObject:value];
  }
  return @(n);
}
static NSNumber *identity(UIButton *b) {
  NSNumber *key = [buttons objectForKey:b];
  if (!key) [buttons setObject:(key = @(++ordinal)) forKey:b];
  return key;
}
static CGFloat opacity(UIView *v, UIView *root) {
  CGFloat alpha = 1;
  for (; v && v != root; v = v.superview) {
    if (v.hidden) return 0;
    alpha *= v.alpha;
  }
  return alpha;
}
static NSArray *visible(UIView *v) {
  if (!v.window || !opacity(v, nil)) return @[];
  CGRect region = [v convertRect:v.window.bounds fromView:v.window];
  for (UIView *p = v; p; p = p.superview) {
    if (p.clipsToBounds) region = CGRectIntersection(region, [v convertRect:p.bounds fromView:p]);
  }
  region = CGRectIntersection(v.bounds, region);
  return CGRectIsEmpty(region) ? @[] : box(region);
}
static void contents(UIView *v, UIView *face, NSMutableArray *labels, NSMutableArray *images) {
  NSArray *rect = box([v convertRect:v.bounds toView:face]);
  NSNumber *alpha = @(opacity(v, face));
  if ([v isKindOfClass:UILabel.class]) {
    UILabel *l = (UILabel *)v;
    [labels addObject:@{@"text":l.attributedText.string ?: l.text ?: @"", @"rect":rect,
      @"visible":visible(v), @"alpha":alpha, @"lines":@(l.numberOfLines),
      @"font":l.font.fontName ?: @"", @"pointSize":@(l.font.pointSize)}];
  } else if ([v isKindOfClass:UIImageView.class] && ((UIImageView *)v).image) {
    UIImage *image = ((UIImageView *)v).image;
    [images addObject:@{@"rect":rect, @"symbol":@(image.isSymbolImage), @"alpha":alpha}];
  }
  for (UIView *child in v.subviews) contents(child, face, labels, images);
}
static NSDictionary *parts(UIButton *b) {
  NSMutableArray *labels = [NSMutableArray new], *images = [NSMutableArray new];
  contents(b, b, labels, images);
  return @{@"labels":labels, @"images":images};
}

static void record(UIButton *b, NSString *setter, NSArray *argument) {
  need([NSThread isMainThread] && events.count < 50000, @"event");
  CFTimeInterval start = CACurrentMediaTime();
  NSNumber *key = identity(b);
  UIWindow *w = b.window;
  UIButtonConfiguration *config = b.configuration;
  NSMutableDictionary *row = [@{
    @"kind":setter ?: @"commit", @"argument":argument ?: @[],
    @"button":key, @"bounds":box(b.bounds), @"frame":box(b.frame), @"center":xy(b.center),
    @"title":config.title ?: @"", @"image":@(config.image != nil),
    @"parent":@(b.superview != nil), @"window":@(w != nil)
  } mutableCopy];
  if (!setter) {
    row[@"id"] = b.accessibilityIdentifier ?: @"";
    row[@"alpha"] = @(opacity(b, nil));
    row[@"visible"] = visible(b);
    row[@"parts"] = parts(b);
    if (w.windowScene) {
      UIWindowScene *scene = w.windowScene;
      if (w.isKeyWindow) borrower = w;
      row[@"key"] = @(w.isKeyWindow);
      row[@"scene"] = @(scene.activationState);
      row[@"screen"] = box([b convertRect:b.bounds toCoordinateSpace:scene.screen.coordinateSpace]);
      row[@"locale"] = NSLocale.currentLocale.localeIdentifier;
      row[@"zone"] = NSTimeZone.defaultTimeZone.name;
      // Reproduce the pixel origin and the traits in the independent measurement.
      CGFloat s = scene.screen.scale;
      CGPoint p = [b convertPoint:b.bounds.origin toCoordinateSpace:scene.screen.coordinateSpace];
      row[@"face"] = indexOf(faces, @{@"title":row[@"title"], @"image":row[@"image"],
        @"trait":indexOf(traits, [b.traitCollection copy]), @"bounds":box(b.bounds),
        @"phase":xy(CGPointMake(p.x-floor(p.x*s)/s, p.y-floor(p.y*s)/s))});
      CALayer *layer = b.layer.presentationLayer;
      CALayer *window = w.layer.presentationLayer;
      if (layer && window) row[@"presented"] = box([layer convertRect:layer.bounds toLayer:window]);
    }
    if ([lastCommit[key] isEqual:row]) return;
    lastCommit[key] = [row copy];
  }
  row[@"start"] = @(start);
  row[@"end"] = @(CACurrentMediaTime());
  [events addObject:row];
}

static IMP frameIMP, centerIMP, boundsIMP, configIMP, windowIMP;
static void frame(UIButton *b, SEL sel, CGRect r) {
  ((void (*)(id, SEL, CGRect))frameIMP)(b,sel,r);
  record(b, @"frame", box(r));
}
static void bounds(UIButton *b, SEL sel, CGRect r) {
  ((void (*)(id, SEL, CGRect))boundsIMP)(b,sel,r);
  record(b, @"bounds", box(r));
}
static void center(UIButton *b, SEL sel, CGPoint p) {
  ((void (*)(id, SEL, CGPoint))centerIMP)(b,sel,p);
  record(b, @"center", xy(p));
}
static void configure(UIButton *b, SEL sel, UIButtonConfiguration *c) {
  ((void (*)(id, SEL, id))configIMP)(b,sel,c);
  record(b, @"configuration", nil);
}
static void move(UIButton *b, SEL sel) {
  ((void (*)(id, SEL))windowIMP)(b,sel);
  record(b, @"move", nil);
}

static NSDictionary *environment(UITraitCollection *t) {
  return @{@"category":t.preferredContentSizeCategory, @"weight":@(t.legibilityWeight),
    @"scale":@(t.displayScale), @"contrast":@(t.accessibilityContrast),
    @"direction":@(t.layoutDirection), @"style":@(t.userInterfaceStyle),
    @"horizontal":@(t.horizontalSizeClass), @"vertical":@(t.verticalSizeClass)};
}
static NSDictionary *reference(UIView *bench, NSDictionary *face, CGFloat width, BOOL copyBox) {
  UITraitCollection *t = traits[[face[@"trait"] unsignedIntegerValue]];
  UIButton *b = [[UIButton alloc] initWithFrame:CGRectZero];
  b.traitOverrides.preferredContentSizeCategory = t.preferredContentSizeCategory;
  b.traitOverrides.legibilityWeight = t.legibilityWeight;
  b.traitOverrides.accessibilityContrast = t.accessibilityContrast;
  b.traitOverrides.displayScale = t.displayScale;
  b.traitOverrides.layoutDirection = t.layoutDirection;
  b.traitOverrides.userInterfaceStyle = t.userInterfaceStyle;
  b.traitOverrides.horizontalSizeClass = t.horizontalSizeClass;
  b.traitOverrides.verticalSizeClass = t.verticalSizeClass;
  [bench addSubview:b];
  [b updateTraitsIfNeeded];
  [t performAsCurrentTraitCollection:^{
    UIButtonConfiguration *c = [UIButtonConfiguration grayButtonConfiguration];
    if ([face[@"image"] boolValue]) c.image = [UIImage systemImageNamed:@"calendar"];
    else if ([face[@"title"] length]) c.title = face[@"title"];
    b.configuration = c;
    [b updateConfiguration];
  }];
  CGFloat s = t.displayScale;
  CGSize fit = [b sizeThatFits:CGSizeMake(width, 4096)];
  NSArray *p = face[@"phase"], *r = face[@"bounds"];
  b.frame = CGRectMake([p[0] doubleValue], [p[1] doubleValue],
    copyBox ? [r[2] doubleValue] : MIN(width, fit.width),
    copyBox ? [r[3] doubleValue] : fit.height);
  [b layoutIfNeeded];

  // Pin all four edges so installing a baseline constraint can't silently
  // put the button back at its unconstrained intrinsic size.
  CGRect requested = b.frame;
  NSDictionary *before = parts(b);
  b.translatesAutoresizingMaskIntoConstraints = NO;
  UILayoutGuide *mark = [UILayoutGuide new];
  [bench addLayoutGuide:mark];
  [NSLayoutConstraint activateConstraints:@[
    [b.leftAnchor constraintEqualToAnchor:bench.leftAnchor constant:requested.origin.x],
    [b.topAnchor constraintEqualToAnchor:bench.topAnchor constant:requested.origin.y],
    [b.widthAnchor constraintEqualToConstant:requested.size.width],
    [b.heightAnchor constraintEqualToConstant:requested.size.height],
    [mark.topAnchor constraintEqualToAnchor:b.firstBaselineAnchor],
    [mark.leadingAnchor constraintEqualToAnchor:bench.leadingAnchor],
    [mark.widthAnchor constraintEqualToConstant:0],
    [mark.heightAnchor constraintEqualToConstant:0]
  ]];
  [bench setNeedsLayout];
  [bench layoutIfNeeded];
  NSDictionary *result = @{@"fit":@[@(fit.width), @(fit.height)], @"frame":box(b.frame),
    @"before":before, @"requested":box(requested), @"proposal":@(width),
    @"ambiguous":@(b.hasAmbiguousLayout || mark.hasAmbiguousLayout),
    @"baseline":@(CGRectGetMinY(mark.layoutFrame)-CGRectGetMinY(b.frame)),
    @"scale":@(s), @"category":environment(b.traitCollection), @"parts":parts(b)};
  [bench removeLayoutGuide:mark];
  [b removeFromSuperview];
  return result;
}

static void save(NSString *token) {
  if (saving || !borrower || !events.count) return;
  saving = YES;
  NSArray *saw = [events copy], *examples = [faces copy];
  NSMutableArray *sizes = [NSMutableArray new], *env = [NSMutableArray new];
  for (UITraitCollection *t in traits) [env addObject:environment(t)];
  UIView *bench = [[UIView alloc] initWithFrame:borrower.bounds];
  bench.alpha = 0;
  bench.userInteractionEnabled = NO;
  bench.accessibilityElementsHidden = YES;
  [borrower addSubview:bench];
  for (NSDictionary *f in examples) {
    [sizes addObject:@{@"original":reference(bench,f,4096,YES),
      @"natural":reference(bench,f,4096,NO), @"wide":reference(bench,f,320,NO),
      @"narrow":reference(bench,f,152,NO)}];
  }
  [bench removeFromSuperview];
  NSURL *docs = [NSFileManager.defaultManager URLsForDirectory:NSDocumentDirectory
                                                    inDomains:NSUserDomainMask].firstObject;
  NSURL *file = [docs URLByAppendingPathComponent:
    [NSString stringWithFormat:@"due-%@-%lu.json",token,(unsigned long)++visit]];
  NSProcessInfo *p = NSProcessInfo.processInfo;
  NSDictionary *receipt = @{@"token":token, @"pid":@(p.processIdentifier),
    @"path":NSBundle.mainBundle.executablePath, @"system":p.operatingSystemVersionString,
    @"device":p.environment[@"SIMULATOR_UDID"] ?: @"",
    @"events":saw, @"traits":env, @"faces":examples, @"references":sizes};
  NSData *data = [NSJSONSerialization dataWithJSONObject:receipt options:NSJSONWritingSortedKeys error:nil];
  need([data writeToURL:file atomically:YES], @"the end of the visit");
  saving = NO;
}
static IMP replace(Class cls, SEL sel, IMP imp) {
  Method method = class_getInstanceMethod(cls,sel);
  need(method != NULL, NSStringFromSelector(sel));
  IMP old = method_getImplementation(method);
  if (!class_addMethod(cls,sel,imp,method_getTypeEncoding(method))) {
    need(method_setImplementation(method,imp) == old, @"the previous method");
  }
  need(class_getMethodImplementation(cls,sel) == imp, @"the observer");
  return old;
}
__attribute__((constructor)) static void start(void) {
  @autoreleasepool {
    if (![NSBundle.mainBundle.bundleIdentifier isEqual:@"org.example.loans"]) return;
    NSString *token = NSProcessInfo.processInfo.environment[@"LOANS_TOKEN"];
    if (!token) return;
    NSCharacterSet *invalid = [[NSCharacterSet characterSetWithCharactersInString:@"0123456789abcdef"] invertedSet];
    need(token.length == 32 && [token rangeOfCharacterFromSet:invalid].location == NSNotFound, @"visit ID");

    Class cls = NSClassFromString(@"Loans.SceneDatePicker");
    need(cls && [cls isSubclassOfClass:UIButton.class], @"Loans’ picker");
    buttons = [NSMapTable weakToStrongObjectsMapTable];
    events = [NSMutableArray new]; faces = [NSMutableArray new];
    traits = [NSMutableArray new]; lastCommit = [NSMutableDictionary new];
    frameIMP = replace(cls, @selector(setFrame:), (IMP)frame);
    boundsIMP = replace(cls, @selector(setBounds:), (IMP)bounds);
    centerIMP = replace(cls, @selector(setCenter:), (IMP)center);
    configIMP = replace(cls, @selector(setConfiguration:), (IMP)configure);
    windowIMP = replace(cls, @selector(didMoveToWindow), (IMP)move);

    CFRunLoopObserverRef post = CFRunLoopObserverCreateWithHandler(NULL,kCFRunLoopBeforeWaiting,
      true,LONG_MAX,^(CFRunLoopObserverRef ref, CFRunLoopActivity activity){
        if (saving) return;
        for (UIButton *b in buttons.keyEnumerator.allObjects) record(b,nil,nil);
      });
    CFRunLoopAddObserver(CFRunLoopGetMain(),post,kCFRunLoopCommonModes);
    CFRelease(post);
    NSURL *docs = [NSFileManager.defaultManager URLsForDirectory:NSDocumentDirectory
                                                        inDomains:NSUserDomainMask].firstObject;
    NSURL *request = [docs URLByAppendingPathComponent:[token stringByAppendingString:@".end"]];
    int fd = open(request.fileSystemRepresentation,O_CREAT|O_EXCL|O_NOFOLLOW|O_CLOEXEC|O_RDWR,0600);
    need(fd >= 0, @"the visit file");
    endOfVisit = dispatch_source_create(DISPATCH_SOURCE_TYPE_VNODE,fd,
      DISPATCH_VNODE_WRITE|DISPATCH_VNODE_EXTEND,dispatch_get_main_queue());
    dispatch_source_set_cancel_handler(endOfVisit, ^{ close(fd); });
    dispatch_source_set_event_handler(endOfVisit, ^{
      char message[33];
      if (pread(fd,message,sizeof message,0) == 32 && !memcmp(message,token.UTF8String,32)) {
        CFRunLoopRemoveObserver(CFRunLoopGetMain(),post,kCFRunLoopCommonModes);
        save(token);
        dispatch_source_cancel(endOfVisit);
      }
    });
    dispatch_resume(endOfVisit);
  }
}
