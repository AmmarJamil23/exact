// Pair main and owner stacks on the Mach clock used for the real touches.
// Run only in the example app. Don't stop both threads at once.
#import "threads.h"
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#import <dlfcn.h>
#import <mach-o/dyld.h>
#import <mach-o/loader.h>
#import <mach/mach.h>
#import <mach/mach_time.h>
#import <pthread.h>
#import <stdatomic.h>
#import <time.h>
#import <uuid/uuid.h>

enum { Main, Owner, Roles, Depth = 128, Limit = 12000 };
static struct Target {
  uint64_t tid;
  thread_act_t port;
  uintptr_t low, high;
} targets[Roles];
enum Tail { Unread, Root, OffStack, Misaligned, Full, BelowSP, Backwards };
static struct Reading {
  unsigned role, frames, epoch;
  int info, state, suspend, read;
  enum Tail tail;
  uint64_t begin, user, system, before, paused, until, end;
  uintptr_t pc[Depth]; // Stopped PC, LR register, then saved returns in FP order.
} *readings;
static unsigned used;
static uint64_t cost[2], span[6];
static atomic_bool done;
static atomic_uint removals;
static pthread_t sampler;

// Resolve stack bounds outside sampling. Stay inside the readable part
// of the mapping containing the top of this pthread's stack.
static struct Target bounds(thread_act_t t, pthread_t pt) {
  uint64_t tid;
  if (pthread_threadid_np(pt, &tid))
    abort();
  thread_identifier_info_data_t ident;
  mach_msg_type_number_t n = THREAD_IDENTIFIER_INFO_COUNT;
  if (thread_info(t, THREAD_IDENTIFIER_INFO, (thread_info_t)&ident, &n) ||
      n != THREAD_IDENTIFIER_INFO_COUNT || ident.thread_id != tid)
    abort();
  uintptr_t high = (uintptr_t)pthread_get_stackaddr_np(pt);
  size_t size = pthread_get_stacksize_np(pt);
  if (!size || size >= high)
    abort();
  vm_address_t base = high - 1;
  vm_size_t length;
  vm_region_basic_info_data_64_t region;
  n = VM_REGION_BASIC_INFO_COUNT_64;
  mach_port_t object = MACH_PORT_NULL;
  if (vm_region_64(mach_task_self(), &base, &length, VM_REGION_BASIC_INFO_64,
                   (vm_region_info_t)&region, &n, &object) ||
      base >= high || high - base > length || !(region.protection & VM_PROT_READ))
    abort();
  if (object)
    mach_port_deallocate(mach_task_self(), object);
  return (struct Target){tid, t, MAX(base, high - size), high};
}

static void findTargets(struct Target *pair) {
  if (!pthread_main_np())
    abort();
  pair[Main] = bounds(mach_thread_self(), pthread_self());
  thread_act_array_t ports;
  mach_msg_type_number_t n;
  if (task_threads(mach_task_self(), &ports, &n))
    abort();
  for (unsigned i = 0; i < n; ++i) {
    thread_extended_info_data_t info;
    mach_msg_type_number_t length = THREAD_EXTENDED_INFO_COUNT;
    if (!thread_info(ports[i], THREAD_EXTENDED_INFO, (thread_info_t)&info, &length) &&
        length == THREAD_EXTENDED_INFO_COUNT &&
        !strncmp(info.pth_name, "exact.owner", sizeof info.pth_name)) {
      pthread_t p = pthread_from_mach_thread_np(ports[i]);
      char name[64];
      if (!p || pthread_getname_np(p, name, sizeof name) || strcmp(name, "exact.owner") ||
          pair[Owner].tid)
        abort();
      pair[Owner] = bounds(ports[i], p);
    } else {
      mach_port_deallocate(mach_task_self(), ports[i]);
    }
  }
  vm_deallocate(mach_task_self(), (vm_address_t)ports, n * sizeof(*ports));
  if (!pair[Owner].tid || pair[Owner].tid == pair[Main].tid)
    abort();
}

static struct Reading *next(unsigned role) {
  struct Reading *r = &readings[used++];
  struct Target t = targets[role];
  thread_basic_info_data_t cpu;
  mach_msg_type_number_t n = THREAD_BASIC_INFO_COUNT;
  r->role = role;
  r->read = -1;
  r->begin = mach_absolute_time();
  r->epoch = atomic_load(&removals);
  r->info = thread_info(t.port, THREAD_BASIC_INFO, (thread_info_t)&cpu, &n);
  if (!r->info && n != THREAD_BASIC_INFO_COUNT)
    r->info = -1;
  if (!r->info) {
    r->state = cpu.run_state;
    r->user = cpu.user_time.seconds * 1000000ULL + cpu.user_time.microseconds;
    r->system = cpu.system_time.seconds * 1000000ULL + cpu.system_time.microseconds;
  }
  return r;
}

// While stopped, touch only the inline frame records, clocks and Mach
// thread calls. Do symbol lookup and all ObjC work after sampling ends.
__attribute__((noinline)) static void snapshot(struct Reading *r) {
  const struct Target *t = &targets[r->role];
  arm_thread_state64_t state;
  mach_msg_type_number_t n = ARM_THREAD_STATE64_COUNT;
  r->before = mach_absolute_time();
  r->suspend = thread_suspend(t->port);
  if (!r->suspend) {
    r->paused = mach_absolute_time();
    r->read = thread_get_state(t->port, ARM_THREAD_STATE64, (thread_state_t)&state, &n);
    if (!r->read && n != ARM_THREAD_STATE64_COUNT)
      r->read = -2;
    if (!r->read) {
      r->pc[r->frames++] = (uintptr_t)arm_thread_state64_get_pc(state);
      r->pc[r->frames++] = (uintptr_t)arm_thread_state64_get_lr(state);
      uintptr_t sp = (uintptr_t)arm_thread_state64_get_sp(state);
      uintptr_t fp = (uintptr_t)arm_thread_state64_get_fp(state);
      for (;;) {
        if (!fp) {
          r->tail = Root;
          break;
        }
        if (sp < t->low || sp >= t->high || fp < t->low || fp > t->high - 16) {
          r->tail = OffStack;
          break;
        }
        if (fp < sp) {
          r->tail = BelowSP;
          break;
        }
        if (fp % 8) {
          r->tail = Misaligned;
          break;
        }
        if (r->frames == Depth) {
          r->tail = Full;
          break;
        }
        const uintptr_t *words = (const uintptr_t *)fp;
        if (!words[1]) {
          r->tail = Root;
          break;
        }
        r->pc[r->frames++] = words[1];
        if (words[0] && words[0] <= fp) {
          r->tail = Backwards;
          break;
        }
        fp = words[0];
      }
    }
    r->until = mach_absolute_time();
    if (thread_resume(t->port))
      __builtin_trap();
  }
  r->end = mach_absolute_time();
}

static void *collect(void *arg) {
  // Exercise these imports before the first stop.
  arm_thread_state64_t st;
  mach_msg_type_number_t n = ARM_THREAD_STATE64_COUNT;
  if (!thread_get_state(MACH_PORT_NULL, ARM_THREAD_STATE64, (thread_state_t)&st, &n) ||
      !thread_resume(MACH_PORT_NULL))
    abort();
  cost[0] = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID);
  for (unsigned i = 0; used + 2 <= Limit && !atomic_load(&done); ++i) {
    snapshot(next(i % 2));
    snapshot(next((i + 1) % 2));
    // Visit each delay from 7 to 13 ms in steps of 100 us. No catch-up bursts.
    nanosleep(&(struct timespec){.tv_nsec = 7000000 + 100000 * ((17 * i) % 61)}, NULL);
  }
  cost[1] = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID);
  return NULL;
}

__attribute__((noinline)) static void knownWork(void) {
  span[0] = mach_absolute_time();
  uint64_t start = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID);
  if (!start)
    abort();
  uint64_t until = start + 320000000;
  uint64_t timeout = clock_gettime_nsec_np(CLOCK_UPTIME_RAW) + 10000000000;
  while (clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) < until) {
    if (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) > timeout)
      abort();
    for (int i = 0; i < 4096; ++i)
      __asm__ volatile("nop");
  }
  span[1] = mach_absolute_time();
}
static dispatch_semaphore_t wake;
static void *later(void *arg) {
  span[3] = mach_absolute_time();
  nanosleep(&(struct timespec){.tv_nsec = 320000000}, NULL);
  span[4] = mach_absolute_time();
  dispatch_semaphore_signal(wake);
  return NULL;
}

__attribute__((noinline)) static void knownWait(void) {
  wake = dispatch_semaphore_create(0);
  pthread_t t;
  if (pthread_create(&t, NULL, later, NULL))
    abort();
  span[2] = mach_absolute_time();
  dispatch_semaphore_wait(wake, DISPATCH_TIME_FOREVER);
  span[5] = mach_absolute_time();
  if (pthread_join(t, NULL))
    abort();
}

static void removed(const struct mach_header *h, intptr_t slide) { atomic_fetch_add(&removals, 1); }

void startBoth(BOOL calibrate) {
  if (readings)
    abort();
  readings = calloc(Limit, sizeof(*readings));
  if (!readings)
    abort();
  volatile char *p = (volatile char *)readings;
  for (size_t i = 0; i < Limit * sizeof(*readings); i += 4096)
    p[i] = 0;
  findTargets(targets);
  _dyld_register_func_for_remove_image(removed);
  if (pthread_create(&sampler, NULL, collect, NULL))
    abort();
  if (calibrate) {
    knownWork();
    knownWait();
  }
}

// Resolve only sampled *instructions* in mapped code. No registers, stack
// bytes, absolute addresses or paths leave the app. A removal between a
// sample and this lookup invalidates that sample's symbol IDs.
enum { MaxImages = 4096 };
static struct Image {
  uuid_string_t uuid;
  char name[128];
} images[MaxImages];
static unsigned imageCount;
static uintptr_t *keys;
static unsigned distinct;
static struct Site {
  unsigned image;
  const char *branch;
  char *symbol;
  uintptr_t offset, nearest, section, size;
} *sites;
static _Thread_local bool exporting;

static int order(const void *a, const void *b) {
  uintptr_t x = *(const uintptr_t *)a, y = *(const uintptr_t *)b;
  return (x > y) - (x < y);
}
static unsigned lower(uintptr_t pc) {
  unsigned l = 0, h = distinct;
  while (l < h) {
    unsigned m = (l + h) / 2;
    if (keys[m] < pc)
      l = m + 1;
    else
      h = m;
  }
  return l;
}
static BOOL printable(const char *word, size_t cap) {
  if (!word || !*word)
    return NO;
  for (size_t i = 0; i < cap; ++i) {
    if (!word[i])
      return YES;
    if (word[i] < 32 || word[i] > 126 || word[i] == '/')
      return NO;
  }
  return NO;
}

static void mapped(const struct mach_header *h, intptr_t slide) {
  // Registration walks resident images synchronously. Only the exporting
  // thread processes these callbacks, with each image still mapped.
  if (!exporting || h->magic != MH_MAGIC_64)
    return;
  const char *first = (const char *)h + sizeof(struct mach_header_64);
  const char *end = first + h->sizeofcmds;
  struct Image image = {0};
  unsigned id = 0;
  if (h->filetype == MH_EXECUTE)
    strlcpy(image.name, "main executable", sizeof image.name);
  const char *p = first;
  for (unsigned i = 0; i < h->ncmds; ++i) {
    const struct load_command *c = (const void *)p;
    if (end - p < sizeof(*c) || c->cmdsize < sizeof(*c) || end - p < c->cmdsize)
      abort();
    if (c->cmd == LC_UUID) {
      const struct uuid_command *u = (const void *)p;
      if (c->cmdsize < sizeof(*u))
        abort();
      uuid_unparse_upper(u->uuid, image.uuid);
    }
    if (c->cmd == LC_ID_DYLIB) {
      const struct dylib_command *d = (const void *)p;
      if (c->cmdsize < sizeof(*d))
        abort();
      unsigned off = d->dylib.name.offset;
      if (off < sizeof(*d) || off >= c->cmdsize || !memchr(p + off, 0, c->cmdsize - off))
        abort();
      const char *base = strrchr(p + off, '/');
      base = base ? base + 1 : p + off;
      if (printable(base, sizeof image.name))
        strlcpy(image.name, base, sizeof image.name);
    }
    p += c->cmdsize;
  }
  if (!image.uuid[0])
    return;
  p = first;
  while (p < end) {
    const struct segment_command_64 *seg = (const void *)p;
    p += seg->cmdsize;
    if (seg->cmd != LC_SEGMENT_64)
      continue;
    if (seg->cmdsize < sizeof(*seg) ||
        seg->cmdsize < sizeof(*seg) + (uint64_t)seg->nsects * sizeof(struct section_64))
      abort();
    if (!(seg->initprot & VM_PROT_EXECUTE))
      continue;
    const struct section_64 *s = (const void *)(seg + 1);
    for (unsigned j = 0; j < seg->nsects; ++j, ++s) {
      if (!(s->flags & S_ATTR_PURE_INSTRUCTIONS))
        continue;
      if (s->addr < seg->vmaddr || s->size > seg->vmsize ||
          s->addr - seg->vmaddr > seg->vmsize - s->size)
        abort();
      uintptr_t start = s->addr + slide;
      uintptr_t header = (uintptr_t)h;
      for (unsigned k = lower(start); k < distinct && keys[k] - start < s->size; ++k) {
        uintptr_t pc = keys[k];
        if (pc % 4 || s->size - (pc - start) < 4 || start < header)
          continue;
        if (!id) {
          if (imageCount + 1 >= MaxImages)
            abort();
          id = ++imageCount;
          images[id] = image;
        }
        struct Site *t = &sites[k];
        if (t->image)
          abort();
        t->image = id;
        t->section = start - header;
        t->size = s->size;
        t->offset = pc - header;
        if (seg->initprot & VM_PROT_READ) {
          uint32_t op = *(const uint32_t *)pc;
          if ((op & 0xfc000000) == 0x94000000)
            t->branch = "bl";
          else if ((op & 0xfffffc1f) == 0xd63f0000)
            t->branch = "blr";
        }
        Dl_info d;
        if (dladdr((const void *)pc, &d) && d.dli_fbase == (const void *)h &&
            (uintptr_t)d.dli_saddr >= start && (uintptr_t)d.dli_saddr <= pc &&
            printable(d.dli_sname, 4096)) {
          t->nearest = (uintptr_t)d.dli_saddr - header;
          t->symbol = strdup(d.dli_sname);
          if (!t->symbol)
            abort();
        }
      }
    }
  }
}

static uintptr_t instruction(struct Reading *r, unsigned i) {
  uintptr_t pc = r->pc[i];
  // Except for the stopped PC, record the call site on arm64.
  return i && pc >= 4 && !(pc % 4) ? pc - 4 : pc;
}

NSDictionary *finishBoth(void) {
  atomic_store(&done, true);
  if (pthread_join(sampler, NULL) || !used)
    abort();
  uint64_t stopped = mach_absolute_time();
  struct Target check[Roles] = {0};
  findTargets(check);
  NSMutableDictionary *threads = [NSMutableDictionary new];
  for (unsigned i = 0; i < Roles; ++i) {
    threads[i == Main ? @"main" : @"exact.owner"] = @[ @(targets[i].tid), @(check[i].tid) ];
    mach_port_deallocate(mach_task_self(), check[i].port);
    mach_port_deallocate(mach_task_self(), targets[i].port);
  }
  keys = calloc(used * Depth, sizeof(*keys));
  if (!keys)
    abort();
  unsigned size = 0;
  for (unsigned i = 0; i < used; ++i) {
    struct Reading *r = &readings[i];
    for (unsigned j = 0; j < r->frames; ++j)
      keys[size++] = instruction(r, j);
  }
  qsort(keys, size, sizeof(*keys), order);
  for (unsigned i = 0; i < size; ++i) {
    if (!distinct || keys[i] != keys[distinct - 1])
      keys[distinct++] = keys[i];
  }
  sites = calloc(distinct, sizeof(*sites));
  if (!sites && distinct)
    abort();
  exporting = true;
  _dyld_register_func_for_add_image(mapped);
  exporting = false;
  unsigned epoch = atomic_load(&removals);

  NSMutableArray *code = [NSMutableArray arrayWithObject:NSNull.null];
  for (unsigned i = 1; i <= imageCount; ++i)
    [code addObject:@[ @(images[i].uuid), @(images[i].name) ]];
  NSMutableArray *points = [NSMutableArray new], *samples = [NSMutableArray new];
  for (unsigned i = 0; i < distinct; ++i) {
    struct Site t = sites[i];
    if (!t.image)
      [points addObject:NSNull.null];
    else
      [points addObject:@[
        @(t.image), @(t.offset), @(t.section), @(t.size), @(t.branch ?: ""), @(t.symbol ?: ""),
        @(t.nearest)
      ]];
    free(t.symbol);
  }
  for (unsigned i = 0; i < used; ++i) {
    struct Reading *r = &readings[i];
    NSMutableArray *stack = [NSMutableArray new];
    for (unsigned j = 0; j < r->frames && r->epoch == epoch; ++j)
      [stack addObject:@(lower(instruction(r, j)))];
    [samples addObject:@[
      @(r->role), @(r->epoch), @(r->begin), @(r->before), @(r->paused), @(r->until), @(r->end),
      @(r->info), @(r->state), @(r->user), @(r->system), @(r->suspend), @(r->read), @(r->tail),
      stack
    ]];
  }
  free(keys);
  free(sites);
  free(readings);
  return @{
    @"threads" : threads,
    @"images" : code,
    @"sites" : points,
    @"samples" : samples,
    @"limit" : @(Limit),
    @"depth" : @(Depth),
    @"epoch" : @(epoch),
    @"joined" : @(stopped),
    @"samplerCPU" : @[ @(cost[0]), @(cost[1]) ],
    @"calibration" : @[ @(span[0]), @(span[1]), @(span[2]), @(span[3]), @(span[4]), @(span[5]) ]
  };
}
