#include <unistd.h>
#include <fcntl.h>
#import <UIKit/UIKit.h>
#import <QuartzCore/QuartzCore.h>

// Linked only into the Rows test through XCTest's launch environment.
// Sample the public presentation tree. Keep the order of siblings with equal z.
enum { Limit = 16384 };
typedef struct {
  double parent, slot, z, x, y, x1, y1, x2, y2, x3, y3;
  double hidden, opacity, modelHidden, modelOpacity, fill, contents, clip, radius, mask, level, presenting;
} State;
typedef struct { State state; unsigned seen; } Record;
static Record records[Limit];
static NSMapTable<CALayer *, NSNumber *> *ids;
static FILE *file;
static int out = -1;
static size_t written;
static double priorCost;
static unsigned count, tick;
static BOOL full;

static unsigned identifier(CALayer *model) {
  unsigned n = [ids objectForKey:model].unsignedIntValue;
  if (!n) {
    if (count + 1 >= Limit) { full = YES; return 0; }
    n = ++count;
    [ids setObject:@(n) forKey:model];
  } else if (tick % 60) {
    return n;
  }
  id delegate = model.delegate;
  UIView *view = [delegate isKindOfClass:UIView.class] ? delegate : nil;
  UIResponder *owner = view.nextResponder;
  BOOL menu = NO;
  for (id interaction in view.interactions) {
    if ([interaction isKindOfClass:UIContextMenuInteraction.class]) menu = YES;
  }
  fprintf(file, "L\t%u\t%s\t%s\t%s\t%d\n", n, NSStringFromClass(model.class).UTF8String,
    view ? NSStringFromClass(view.class).UTF8String : "", [owner isKindOfClass:UIViewController.class]
      ? NSStringFromClass(owner.class).UTF8String : "", menu);
  return n;
}

static void visit(CALayer *layer, CALayer *root, CGAffineTransform screen, unsigned parent, unsigned slot, double level, BOOL presenting) {
  CALayer *model = layer.modelLayer ?: layer;
  unsigned n = identifier(model);
  if (!n) return;
  CGRect b = layer.bounds;
  CGPoint a = b.origin, d = CGPointMake(CGRectGetMaxX(b), CGRectGetMaxY(b));
  CGPoint p[] = { a, { d.x, a.y }, { a.x, d.y }, d };
  for (int i = 0; i < 4; ++i) p[i] = CGPointApplyAffineTransform([layer convertPoint:p[i] toLayer:root], screen);
  CGColorRef fill = layer.backgroundColor;
  State v = {
    parent, slot, layer.zPosition,
    p[0].x, p[0].y, p[1].x, p[1].y, p[2].x, p[2].y, p[3].x, p[3].y,
    layer.hidden, layer.opacity, model.hidden, model.opacity, fill ? CGColorGetAlpha(fill) : 0,
    layer.contents != nil, layer.masksToBounds, layer.cornerRadius, layer.mask != nil, level, presenting
  };
  Record *old = &records[n];
  if (old->seen != tick - 1 || !old->seen || memcmp(&v, &old->state, sizeof(v))) {
    double values[sizeof(State) / sizeof(double)];
    memcpy(values, &v, sizeof(v));
    fprintf(file, "S\t%u", n);
    for (unsigned i = 0; i < sizeof(values)/sizeof(double); ++i) fprintf(file, "\t%.9g", values[i]);
    fputc('\n', file);
    old->state = v;
  }
  old->seen = tick;
  unsigned child = 0;
  for (CALayer *item in layer.sublayers) visit(item, root, screen, n, child++, 0, presenting);
}

@interface RowObserver : NSObject
@end
@implementation RowObserver
+ (void)load {
  [[NSNotificationCenter defaultCenter] addObserverForName:UIApplicationDidFinishLaunchingNotification
    object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *event) {
      if (![NSBundle.mainBundle.bundleIdentifier isEqualToString:@"org.example.rows"] || out >= 0) return;
      NSString *path = [NSTemporaryDirectory() stringByAppendingPathComponent:@"row-layers.tsv"];
      out = open(path.fileSystemRepresentation, O_CREAT | O_WRONLY | O_EXCL, 0600);
      if (out < 0) return;
      ids = [NSMapTable weakToStrongObjectsMapTable];
      CADisplayLink *link = [CADisplayLink displayLinkWithTarget:[RowObserver new] selector:@selector(sample:)];
      [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    }];
}

- (void)sample:(CADisplayLink *)link {
  double start = CACurrentMediaTime();
  char *batch = NULL;
  size_t size = 0;
  file = open_memstream(&batch, &size);
  if (!file) { write(out, "incomplete\n", 11); [link invalidate]; return; }
  tick++;
  fprintf(file, "T\t%u\t%.9f\t%.9f\t%.9f\t%.9f\n",
    tick, link.timestamp, link.targetTimestamp, start, priorCost);
  if (tick % 60 == 1) {
    double before = CACurrentMediaTime(), wall = NSDate.date.timeIntervalSince1970;
    fprintf(file, "C\t%.9f\t%.9f\t%.9f\n", before, wall, CACurrentMediaTime());
  }
  unsigned slot = 0;
  for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
    if (![scene isKindOfClass:UIWindowScene.class]) continue;
    for (UIWindow *w in ((UIWindowScene *)scene).windows) {
      CALayer *sample = w.layer.presentationLayer;
      id<UICoordinateSpace> screen = w.windowScene.screen.coordinateSpace;
      CGPoint a = [w convertPoint:CGPointZero toCoordinateSpace:screen];
      CGPoint x = [w convertPoint:CGPointMake(1,0) toCoordinateSpace:screen];
      CGPoint y = [w convertPoint:CGPointMake(0,1) toCoordinateSpace:screen];
      CGAffineTransform axes = CGAffineTransformMake(x.x-a.x,x.y-a.y,y.x-a.x,y.y-a.y,a.x,a.y);
      CALayer *tree = sample ?: w.layer;
      visit(tree, tree, axes, 0, slot++, w.windowLevel, sample != nil);
    }
  }
  for (unsigned n = 1; n <= count; n++) {
    if (records[n].seen == tick - 1 && tick > 1) fprintf(file, "D\t%u\n", n);
  }
  fprintf(file, "E\t%.9f\n", CACurrentMediaTime());
  int failed = ferror(file);
  failed |= fclose(file) != 0;
  written += size;
  if (failed || full || written > 128 * 1024 * 1024 || write(out, batch, size) != (ssize_t)size) {
    write(out, "incomplete\n", 11);
    [link invalidate];
  }
  free(batch);
  priorCost = CACurrentMediaTime() - start;
}
@end
