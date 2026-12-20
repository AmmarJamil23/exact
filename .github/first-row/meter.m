// Count the station and the full board on either side of the timed visit.
// The display callback walks no views and writes no files during the visit.
#import "threads.h"
#import <UIKit/UIKit.h>
#import <QuartzCore/QuartzCore.h>
#import <mach/mach_time.h>
#import <objc/runtime.h>
#import <sys/mman.h>
#import <sys/stat.h>
#import <fcntl.h>
#import <unistd.h>
#import <time.h>

enum { Capacity = 40000, MaxTouches = 80 };
static struct Frame { uint64_t enter, leave; double stamp, target; } frames[Capacity];
static struct Contact {
  uint64_t enter, call, leave;
  CGPoint at;
  double event, touch;
  NSInteger phase;
} taps[MaxTouches];
static NSUInteger total, contacts, otherContacts;
static NSInteger requestedFps;
static NSMapTable<UIWindow *, NSString *> *identities;
static BOOL timing, alignProfiler, wantStacks, calibrate;
static NSString *folder, *name;
static volatile const uint8_t *command;
static void (*deliver)(id, SEL, UIEvent *);

static void track(id app, SEL action, UIEvent *event) {
  if (!timing) { deliver(app, action, event); return; }
  uint64_t enter = mach_absolute_time();
  if (event.type != UIEventTypeTouches) { deliver(app, action, event); return; }
  if (event.allTouches.count != 1) {
    ++otherContacts;
    deliver(app, action, event);
    return;
  }
  NSUInteger i = contacts++;
  if (i < MaxTouches) {
    UITouch *touch = event.allTouches.anyObject;
    taps[i] = (struct Contact){enter, 0, 0, [touch locationInView:nil],
                               event.timestamp, touch.timestamp, touch.phase};
    taps[i].call = mach_absolute_time();
  }
  deliver(app, action, event);
  if (i < MaxTouches) taps[i].leave = mach_absolute_time();
}

static void count(id item, NSMutableDictionary *counts, BOOL layer) {
  NSString *kind = NSStringFromClass([item class]);
  counts[kind] = @([counts[kind] unsignedIntegerValue] + 1);
  NSArray *children;
  if (layer) children = [(CALayer *)item sublayers];
  else children = [(UIView *)item subviews];
  for (id child in children)
    count(child, counts, layer);
}

static void writeFile(NSString *part, NSData *data) {
  NSString *dest = [folder stringByAppendingPathComponent:part];
  NSString *temp = [dest stringByAppendingString:@".pending"];
  if (![data writeToFile:temp options:NSDataWritingWithoutOverwriting error:NULL] ||
      link(temp.fileSystemRepresentation, dest.fileSystemRepresentation) != 0)
    abort();
  unlink(temp.fileSystemRepresentation);
}

// Give Instruments two distinct stack frames with known clock bounds. Run the
// first before the station settles for the push and the second after timing ends.
__attribute__((noinline)) static void arrivalClockStart(void) {
  uint64_t start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
  while (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start < 9000000) {}
}

__attribute__((noinline)) static void arrivalClockEnd(void) {
  uint64_t start = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
  while (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - start < 13000000) {}
}

static void inventory(NSString *part) {
  uint64_t start = mach_absolute_time();
  NSArray *alignment = @[];
  if (alignProfiler) {
    uint64_t before = mach_absolute_time();
    if ([part isEqual:@"station-count.json"]) arrivalClockStart();
    else arrivalClockEnd();
    uint64_t after = mach_absolute_time();
    alignment = @[@(before), @(after)];
  }
  NSMutableArray *clocks = [NSMutableArray new];
  for (int i = 0; i < 20; ++i) {
    uint64_t before = mach_absolute_time();
    uint64_t wall = clock_gettime_nsec_np(CLOCK_REALTIME);
    double media = CACurrentMediaTime();
    uint64_t after = mach_absolute_time();
    [clocks addObject:@[@(before), @(wall), @(media), @(after)]];
  }
  NSMutableArray *windows = [NSMutableArray new];
  for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
    if (![scene isKindOfClass:UIWindowScene.class]) continue;
    for (UIWindow *w in ((UIWindowScene *)scene).windows) {
      NSMutableDictionary *views = [NSMutableDictionary new];
      NSMutableDictionary *layers = [NSMutableDictionary new];
      count(w, views, NO);
      count(w.layer, layers, YES);
      NSString *identity = [identities objectForKey:w];
      if (!identity) {
        identity = NSUUID.UUID.UUIDString;
        [identities setObject:identity forKey:w];
      }
      [windows addObject:@{@"window" : identity,
                           @"class" : NSStringFromClass(w.class), @"key" : @(w.isKeyWindow),
                           @"hidden" : @(w.hidden), @"scene" : @(scene.activationState),
                           @"width" : @(w.bounds.size.width), @"height" : @(w.bounds.size.height),
                           @"views" : views, @"sublayers" : layers}];
    }
  }
  mach_timebase_info_data_t unit;
  if (mach_timebase_info(&unit) != KERN_SUCCESS) abort();
  NSDictionary *report = @{@"visit" : name, @"pid" : @(getpid()), @"windows" : windows,
                           @"profile_span" : alignment, @"clocks" : clocks, @"tick_ns" : @[@(unit.numer), @(unit.denom)],
                           @"start" : @(start), @"end" : @(mach_absolute_time()),
                           @"otherContacts" : @(otherContacts), @"requestedFps" : @(requestedFps),
                           @"contacts" : @(contacts), @"callbacks" : @(total)};
  writeFile(part, [NSJSONSerialization dataWithJSONObject:report options:0 error:NULL]);
}

@interface ArrivalMeter : NSObject
@end
@implementation ArrivalMeter
- (void)frame:(CADisplayLink *)link {
  uint64_t now = mach_absolute_time();
  uint8_t next = *command;
  if (next == 1 && !timing) {
    for (UIScene *s in UIApplication.sharedApplication.connectedScenes) {
      if ([s isKindOfClass:UIWindowScene.class] &&
          s.activationState == UISceneActivationStateForegroundActive) {
        if (requestedFps) abort();
        requestedFps = ((UIWindowScene *)s).screen.maximumFramesPerSecond;
        float n = requestedFps;
        link.preferredFrameRateRange = CAFrameRateRangeMake(n, n, n);
      }
    }
    if (!requestedFps) abort();
    if (wantStacks) startBoth(calibrate);
    inventory(@"station-count.json");
    timing = YES;
  } else if (next == 2 && timing) {
    timing = NO;
    if (wantStacks) {
      NSDictionary *reading = finishBoth();
      NSDictionary *record = @{@"visit":name, @"pid":@(getpid()), @"reading":reading};
      writeFile(@"samples.json", [NSJSONSerialization dataWithJSONObject:record options:0 error:NULL]);
    }
    [link invalidate];
    munmap((void *)command, 1);
    _Static_assert(sizeof(frames[0]) == 32 && sizeof(taps[0]) == 64, "Unexpected data layout");
    writeFile(@"frames.bin", [NSData dataWithBytes:frames length:sizeof(frames[0])*MIN(total,Capacity)]);
    writeFile(@"touches.bin", [NSData dataWithBytes:taps length:sizeof(taps[0])*MIN(contacts,MaxTouches)]);
    inventory(@"table-count.json");
  } else if (timing) {
    NSUInteger i = total++;
    if (i < Capacity) {
      frames[i] = (struct Frame){now, 0, link.timestamp, link.targetTimestamp};
      frames[i].leave = mach_absolute_time();
    }
  }
}
@end

__attribute__((constructor)) static void install(void) {
  dispatch_async(dispatch_get_main_queue(), ^{
    name = NSProcessInfo.processInfo.environment[@"FIRST_REPLY_METER"];
    if (!name || ![[NSUUID alloc] initWithUUIDString:name] ||
        ![NSBundle.mainBundle.bundleIdentifier isEqual:@"org.example.rowvisit"]) return;
    NSString *sample = NSProcessInfo.processInfo.environment[@"FIRST_REPLY_STACKS"];
    calibrate = [sample isEqual:@"calibrate"];
    wantStacks = calibrate || [sample isEqual:@"stacks"];
    alignProfiler = [NSProcessInfo.processInfo.environment[@"FIRST_REPLY_CLOCK_MARKS"] isEqual:@"1"];
    folder = [NSTemporaryDirectory() stringByAppendingPathComponent:name];
    int fd = open([folder stringByAppendingPathComponent:@"step"].fileSystemRepresentation,
                  O_RDONLY | O_NOFOLLOW);
    struct stat info;
    if (fd < 0 || fstat(fd, &info) || !S_ISREG(info.st_mode) || info.st_size != 1) abort();
    command = mmap(NULL, 1, PROT_READ, MAP_SHARED, fd, 0);
    close(fd);
    if (command == MAP_FAILED) abort();

    volatile uint8_t *pages = (volatile uint8_t *)frames;
    for (NSUInteger i = 0; i < sizeof(frames); i += 4096) pages[i] = 0;
    pages = (volatile uint8_t *)taps;
    for (NSUInteger i = 0; i < sizeof(taps); i += 4096) pages[i] = 0;
    identities = [NSMapTable weakToStrongObjectsMapTable];
    Method m = class_getInstanceMethod(UIApplication.class, @selector(sendEvent:));
    deliver = (void (*)(id, SEL, UIEvent *))method_setImplementation(m, (IMP)track);

    CADisplayLink *link = [CADisplayLink displayLinkWithTarget:[ArrivalMeter new]
                                        selector:@selector(frame:)];
    [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
  });
}
