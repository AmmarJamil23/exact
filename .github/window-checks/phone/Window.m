#import <AppKit/AppKit.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <mach/mach_time.h>

// The filter selects just our named Simulator window. Store changed frames
// losslessly, without IOSurface padding. Log the clock even for idle frames.
static NSString *simulator;
static size_t width, height, bytes;
static unsigned images;
static double tickSeconds;
static uint32_t *previous, *pixels;
static FILE *times;
static FILE *movie;
#define FRONT_CHECK(ok) do { if (!(ok)) { fprintf(stderr, "Capture failed at line %d\n", __LINE__); exit(1); } } while (0)

@interface Display : NSObject <SCStreamOutput, SCStreamDelegate>
@end
@implementation Display
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
  fprintf(stderr, "Stream stopped with code %ld\n", (long)error.code);
  exit(1);
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
  double began = tickSeconds * mach_absolute_time();
  NSArray *info = (__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample, NO);
  FRONT_CHECK(type == SCStreamOutputTypeScreen && info.count == 1);
  NSDictionary *row = info[0];
  NSNumber *status = row[SCStreamFrameInfoStatus];
  FRONT_CHECK(status);
  if (status.integerValue == SCFrameStatusComplete) {
    CVPixelBufferRef frame = CMSampleBufferGetImageBuffer(sample);
    FRONT_CHECK(frame && CVPixelBufferGetWidth(frame) == width && CVPixelBufferGetHeight(frame) == height);
    FRONT_CHECK(CVPixelBufferGetPixelFormatType(frame) == kCVPixelFormatType_32BGRA);
    FRONT_CHECK(CVPixelBufferLockBaseAddress(frame, kCVPixelBufferLock_ReadOnly) == 0);
    uint8_t *data = CVPixelBufferGetBaseAddress(frame);
    size_t stride = CVPixelBufferGetBytesPerRow(frame);
    FRONT_CHECK(data && stride >= 4 * width);
    for (unsigned y = 0; y < height; y++)
      memcpy(pixels + y * width, data + y * stride, width * 4);
    FRONT_CHECK(CVPixelBufferUnlockBaseAddress(frame, kCVPixelBufferLock_ReadOnly) == 0);
    if (!images || memcmp(previous, pixels, bytes)) {
      FRONT_CHECK(images * bytes < (size_t)3 * 1024 * 1024 * 1024);
      FRONT_CHECK(fwrite(pixels, 1, bytes, movie) == bytes);
      uint32_t *reuse = previous;
      previous = pixels;
      pixels = reuse;
      if (++images == 1) { puts("ready"); fflush(stdout); }
    }
  }
  CMTime pts = CMSampleBufferGetPresentationTimeStamp(sample);
  uint64_t stamp = [row[SCStreamFrameInfoDisplayTime] unsignedLongLongValue];
  fprintf(times, "%ld\t%u\t%.9f\t%.9f\t%.9f\t%.9f\n", (long)status.integerValue, images,
    CMTimeGetSeconds(pts), tickSeconds * stamp, began, tickSeconds * mach_absolute_time());
  FRONT_CHECK(!ferror(times));
}
@end

static void capture(SCWindow *window) {
  SCContentFilter *filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:window];
  CGSize size = filter.contentRect.size;
  FRONT_CHECK(size.width >= 100 && size.height >= 100);
  // Fit within 880 x 1400. Never upscale the actual backing surface.
  double scale = MIN(filter.pointPixelScale, MIN(880 / size.width, 1400 / size.height));
  width = 2 * (unsigned)(size.width * scale / 2);
  height = 2 * (unsigned)(size.height * scale / 2);
  FRONT_CHECK(width && height);
  bytes = 4 * width * height;
  previous = malloc(bytes); pixels = malloc(bytes);
  movie = fopen("window.bgra", "wx");
  times = fopen("window.tsv", "wx");
  FRONT_CHECK(previous && pixels && movie && times);
  double start = mach_absolute_time() * tickSeconds;
  double wall = NSDate.date.timeIntervalSince1970;
  double end = mach_absolute_time() * tickSeconds;
  fprintf(times, "%u\t%zu\t%zu\t%g\t%g\t%g\t%.9f\t%.9f\t%.9f\n", window.windowID, width, height,
    size.width, size.height, filter.pointPixelScale, start, wall, end);
  SCStreamConfiguration *c = [SCStreamConfiguration new];
  c.width = width; c.height = height;
  c.pixelFormat = kCVPixelFormatType_32BGRA;
  c.showsCursor = NO;
  c.ignoreShadowsSingleWindow = YES;
  c.minimumFrameInterval = CMTimeMake(1, 60);
  c.queueDepth = 6;
  Display *sink = [Display new];
  dispatch_queue_t frames = dispatch_queue_create("observe-window", DISPATCH_QUEUE_SERIAL);
  SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:c delegate:sink];
  FRONT_CHECK([stream addStreamOutput:sink type:SCStreamOutputTypeScreen sampleHandlerQueue:frames error:NULL]);
  [stream startCaptureWithCompletionHandler:^(NSError *error) {
    FRONT_CHECK(!error);
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      getchar();
      [stream stopCaptureWithCompletionHandler:^(NSError *stopped) {
        FRONT_CHECK(!stopped);
        FRONT_CHECK([stream removeStreamOutput:sink type:SCStreamOutputTypeScreen error:NULL]);
        dispatch_async(frames, ^{
          FRONT_CHECK(!fclose(times) && !fclose(movie) && images);
          exit(0);
        });
      }];
    });
  }];
}

static void findWindow(NSString *name, int attempts) {
  [SCShareableContent getShareableContentExcludingDesktopWindows:YES onScreenWindowsOnly:YES
    completionHandler:^(SCShareableContent *content, NSError *error) {
      FRONT_CHECK(content && !error);
      NSMutableArray<SCWindow *> *matches = [NSMutableArray new];
      for (SCWindow *w in content.windows) {
        if ([w.owningApplication.bundleIdentifier isEqualToString:simulator] && [w.title containsString:name])
          [matches addObject:w];
      }
      if (matches.count == 1) {
        SCWindow *w = matches.firstObject;
        pid_t pid = w.owningApplication.processID;
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
        fprintf(stderr, "Capturing window %u, %s, process %d, %s\n",
                w.windowID, w.title.UTF8String, pid, app.bundleURL.fileSystemRepresentation ?: "unknown path");
        capture(w);
        return;
      }
      if (attempts > 0) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC), dispatch_get_main_queue(), ^{
          findWindow(name, attempts - 1);
        });
        return;
      }
      fprintf(stderr, "%lu matching windows\n", matches.count);
      for (SCWindow *w in matches) fprintf(stderr, "%s\n", w.title.UTF8String);
      exit(77);
    }];
}

int main(int argc, char **argv) {
  @autoreleasepool {
    FRONT_CHECK(argc == 3);
    if (!strcmp(argv[1], "--resolve")) {
      NSURL *device = [NSURL URLWithString:[NSString stringWithUTF8String:argv[2]]];
      NSURL *viewer = [NSWorkspace.sharedWorkspace URLForApplicationToOpenURL:device];
      if (!viewer) return 77;
      puts(viewer.fileSystemRepresentation);
      return 0;
    }
    simulator = [NSString stringWithUTF8String:argv[2]];
    FRONT_CHECK(simulator.length);
    if (!CGPreflightScreenCaptureAccess()) {
      fputs("No screen recording access\n", stderr);
      return 77;
    }
    mach_timebase_info_data_t info;
    FRONT_CHECK(mach_timebase_info(&info) == KERN_SUCCESS && info.denom);
    tickSeconds = (double)info.numer / info.denom / 1e9;
    // ScreenCaptureKit needs AppKit's window-server connection.
    NSApplication *app = NSApplication.sharedApplication;
    [app setActivationPolicy:NSApplicationActivationPolicyProhibited];
    [app finishLaunching];
    [NSRunLoop.mainRunLoop addPort:[NSMachPort port] forMode:NSDefaultRunLoopMode];
    findWindow([NSString stringWithUTF8String:argv[1]], 9);
    CFRunLoopRun();
    return 1;
  }
}
