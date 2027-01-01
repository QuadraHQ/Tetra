#include <stdarg.h>
#include <stddef.h>

typedef unsigned long thread_id;

int snprintf(char *, size_t, const char *, ...);
int vsnprintf(char *, size_t, const char *, va_list);
void qsort(void *, size_t, size_t, int (*)(const void *, const void *));
int pthread_create(thread_id *, const void *, void *(*)(void *), void *);
int pthread_join(thread_id, void **);
void pthread_exit(void *) __attribute__((noreturn));
int setjmp(long *) __attribute__((returns_twice));
void longjmp(long *, int) __attribute__((noreturn));
int stat(const char *, void *);
long syscall(long, ...);
unsigned long getauxval(unsigned long);
int epoll_create1(int);
int epoll_ctl(int, int, int, void *);
int epoll_wait(int, void *, int, int);
int eventfd(unsigned, int);
int close(int);

static int constructed;

__attribute__((constructor)) static void construct(void) { constructed = 42; }

int constructor_result(void) { return constructed; }

long weigh_integers(long a, long b, long c, long d, long e, long f, long g, long h, long i, long j) {
    return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * h + 9 * i + 10 * j;
}

double weigh_floats(double a, double b, double c, double d, double e, double f, double g, double h) {
    return a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * h;
}

double interleave(long a, double t, long b, double u, long c, double v, long d, double w, long e, double x, long f, double y, long g, double z, long h, double last, long i) {
    return a * t + b * u + c * v + d * w + e * x + f * y + g * z + h * last + i;
}

float mix(int a, float b, long c, double d, unsigned char e) { return a * b + c * (float)d + e; }

struct pair { long first, second; };

struct pair swap(long a, long b) { return (struct pair){b, a}; }

typedef long (*integer_callback)(long, long, long, long, long, long, long, long, long, long);
typedef double (*float_callback)(int, double, int, double);

long call_with_ten_integers(integer_callback callback) { return callback(1, 2, 3, 4, 5, 6, 7, 8, 9, 10) + 1; }

double call_with_floats(float_callback callback, double scale) { return callback(1, 2.5, 3, 4.5) * scale; }

int format_directly(char *out, size_t size) {
    return snprintf(out, size, "%d %s %.2f %d %d %d %d %.1f %d %ld %c", 1, "two", 3.25, 4, 5, 6, 7, 8.5, 9, 1L << 40, 'x');
}

static int forward(char *out, size_t size, const char *format, ...) {
    va_list list;
    va_start(list, format);
    int first = va_arg(list, int);
    int written = first == 1 ? vsnprintf(out, size, format, list) : -1;
    va_end(list);
    return written;
}

int format_through_list(char *out, size_t size) {
    return forward(out, size, "%s %.2f %d %d %d %d %d %.1f %d %ld %c", 1, "two", 3.25, 4, 5, 6, 7, 8, 8.5, 9, 1L << 40, 'x');
}

static int descending(const void *a, const void *b) { return *(const int *)b - *(const int *)a; }

void sort_descending(int *values, size_t count) { qsort(values, count, sizeof(int), descending); }

static long *thread_slot(void) { return (long *)((char *)__builtin_thread_pointer() + 64); }

static void *remember_in_thread(void *value) {
    *thread_slot() = (long)value;
    int number = 7;
    sort_descending(&number, 1);
    return (void *)(*thread_slot() + number);
}

static void *leave_early(void *value) { pthread_exit((char *)value + 1); }

static long result_of(void *(*entry)(void *), long argument) {
    thread_id thread;
    void *result;
    if (pthread_create(&thread, 0, entry, (void *)argument) != 0) return -1;
    pthread_join(thread, &result);
    return (long)result;
}

int threads_keep_their_own_storage(void) {
    *thread_slot() = 11;
    long other = result_of(remember_in_thread, 22);
    return *thread_slot() == 11 && other == 29;
}

long value_of_a_thread_that_exits_early(void) { return result_of(leave_early, 99); }

static __attribute__((noinline)) void jump_back(long *buffer, int depth) {
    if (depth == 0) longjmp(buffer, 5);
    jump_back(buffer, depth - 1);
    __asm__ volatile("");
}

int jumps_out_of_nested_calls(int kept) {
    long buffer[32];
    int jumped = setjmp(buffer);
    if (jumped == 0) jump_back(buffer, 4);
    return jumped * 100 + kept;
}

struct file_status { unsigned long device, inode; unsigned mode, links, user, group; unsigned long special, padding; long size, rest[10]; };

long size_of_file(const char *path) {
    struct file_status status;
    return stat(path, &status) == 0 ? status.size : -1;
}

long raw_and_wrapped_thread_ids_agree(void) {
    register long number __asm__("x8") = 178;
    register long result __asm__("x0");
    __asm__ volatile("svc #0" : "=r"(result) : "r"(number) : "memory");
    return result == syscall(178) && result > 0;
}

struct event { unsigned events; unsigned long data; };

unsigned long waits_for_an_event(void) {
    int epoll = epoll_create1(0), ready = eventfd(1, 0);
    struct event wanted = {1, 0x1234567890abcdefUL}, got[2] = {{0, 0}, {0, 0}};
    epoll_ctl(epoll, 1, ready, &wanted);
    int count = epoll_wait(epoll, got, 2, 1000);
    close(ready);
    close(epoll);
    return count == 1 ? got[0].data : 0;
}

int counter_moves_forward(void) {
    unsigned long first, second;
    __asm__ volatile("mrs %0, cntvct_el0" : "=r"(first));
    __asm__ volatile("isb\n mrs %0, cntvct_el0" : "=r"(second));
    return second >= first && first != 0;
}

float sum_of_squares(const float *values, int count) {
    float sum = 0;
    for (int i = 0; i < count; i++) sum += values[i] * values[i];
    return sum;
}

int pick(int which) {
    switch (which) {
    case 0: return 17;
    case 1: return which * 31 + constructed;
    case 2: return -4;
    case 3: return constructed * constructed;
    case 4: return which << 5;
    case 5: return 1000 - constructed;
    case 6: return constructed / 5;
    default: return 0;
    }
}

struct __attribute__((aligned(16))) words { unsigned long low, high; };

static void add_to_words(struct words *shared, unsigned long amount) {
    unsigned long low, high;
    unsigned failed;
    do {
        __asm__ volatile("ldaxp %0, %1, [%2]" : "=&r"(low), "=&r"(high) : "r"(shared) : "memory");
        low += amount;
        high -= amount;
        __asm__ volatile("stlxp %w0, %1, %2, [%3]" : "=&r"(failed) : "r"(low), "r"(high), "r"(shared) : "memory");
    } while (failed);
}

void add_repeatedly(struct words *shared, int times) {
    while (times--) add_to_words(shared, 3);
}

long add_to_half_words(unsigned long *shared) {
    unsigned low, high, failed;
    do {
        __asm__ volatile("ldxp %w0, %w1, [%2]" : "=&r"(low), "=&r"(high) : "r"(shared) : "memory");
        __asm__ volatile("stxp %w0, %w1, %w2, [%3]" : "=&r"(failed) : "r"(high), "r"(low), "r"(shared) : "memory");
    } while (failed);
    __asm__ volatile("stxp %w0, %w1, %w2, [%3]" : "=&r"(failed) : "r"(0), "r"(0), "r"(shared) : "memory");
    return failed;
}

__asm__(".globl runs_past_a_region_without_unwind_entries\n"
        "runs_past_a_region_without_unwind_entries:\n"
        ".rept 1000\n add x0, x0, #1\n .endr\n ret\n");

__attribute__((naked)) long call_on_stack(long (*callback)(long, long), void *top) {
    __asm__("stp x29, x30, [sp, #-32]!\n"
            "str x19, [sp, #16]\n"
            "mov x19, sp\n"
            "mov x8, x0\n"
            "sub sp, x1, #16\n"
            "mov x0, #30\n"
            "mov x1, #12\n"
            "blr x8\n"
            "mov sp, x19\n"
            "ldr x19, [sp, #16]\n"
            "ldp x29, x30, [sp], #32\n"
            "ret");
}

int has_atomics(void) { return (getauxval(16) >> 8) & 1; }

enum { GENERAL_REGISTERS = 29, VECTOR_REGISTERS = 32, FIRST_KEPT_GENERAL = 19, FIRST_KEPT_VECTOR = 8, LAST_KEPT_VECTOR = 15 };

struct registers { unsigned long general[GENERAL_REGISTERS], stack_moved, vectors[VECTOR_REGISTERS][2]; };

#define FOR_EACH_GENERAL_REGISTER(instructions) ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,18,19,20,21,22,23,24,25,26,27,28\n" instructions ".endr\n"
#define FOR_EACH_VECTOR_REGISTER(instructions) ".irp n, 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31\n" instructions ".endr\n"
#define SET_REGISTERS_FROM(first) \
    FOR_EACH_VECTOR_REGISTER("mov x0, #(" first " + 100 + \\n)\n dup v\\n\\().2d, x0\n") \
    FOR_EACH_GENERAL_REGISTER("mov x\\n, #(" first " + \\n)\n")

__attribute__((naked)) static void set_registers_and_call(void (*called)(void), long times, struct registers *found) {
    __asm__("stp x29, x30, [sp, #-192]!\n"
            "mov x29, sp\n"
            "stp x19, x20, [sp, #16]\n"
            "stp x21, x22, [sp, #32]\n"
            "stp x23, x24, [sp, #48]\n"
            "stp x25, x26, [sp, #64]\n"
            "stp x27, x28, [sp, #80]\n"
            "stp d8, d9, [sp, #96]\n"
            "stp d10, d11, [sp, #112]\n"
            "stp d12, d13, [sp, #128]\n"
            "stp d14, d15, [sp, #144]\n"
            "stp x0, x1, [sp, #160]\n"
            "str x2, [sp, #176]\n"
            SET_REGISTERS_FROM("0x4000")
            "1: ldr x16, [sp, #160]\n"
            "blr x16\n"
            "ldr x16, [sp, #168]\n"
            "sub x16, x16, #1\n"
            "str x16, [sp, #168]\n"
            "cbnz x16, 1b\n"
            "ldr x16, [x29, #176]\n"
            FOR_EACH_GENERAL_REGISTER("str x\\n, [x16, #(8 * \\n)]\n")
            "mov x17, sp\n"
            "sub x17, x29, x17\n"
            "str x17, [x16, #232]\n"
            "add x16, x16, #240\n"
            FOR_EACH_VECTOR_REGISTER("str q\\n, [x16, #(16 * \\n)]\n")
            "mov sp, x29\n"
            "ldp d14, d15, [sp, #144]\n"
            "ldp d12, d13, [sp, #128]\n"
            "ldp d10, d11, [sp, #112]\n"
            "ldp d8, d9, [sp, #96]\n"
            "ldp x27, x28, [sp, #80]\n"
            "ldp x25, x26, [sp, #64]\n"
            "ldp x23, x24, [sp, #48]\n"
            "ldp x21, x22, [sp, #32]\n"
            "ldp x19, x20, [sp, #16]\n"
            "ldp x29, x30, [sp], #192\n"
            "ret");
}

int registers_lost_by_calling(void (*called)(void), long times, int only_those_every_call_keeps) {
    struct registers found;
    set_registers_and_call(called, times, &found);
    int lost = found.stack_moved != 0;
    for (int n = only_those_every_call_keeps ? FIRST_KEPT_GENERAL : 0; n < GENERAL_REGISTERS; n++)
        if (n != 16 && n != 17) lost += found.general[n] != 0x4000 + n;
    for (int n = 0; n < VECTOR_REGISTERS; n++) {
        int kept = n >= FIRST_KEPT_VECTOR && n <= LAST_KEPT_VECTOR;
        if (kept || !only_those_every_call_keeps) lost += found.vectors[n][0] != 0x4000 + 100 + n;
        if (!only_those_every_call_keeps) lost += found.vectors[n][1] != 0x4000 + 100 + n;
    }
    return lost;
}

__attribute__((naked)) void does_nothing(void) { __asm__("ret"); }

__attribute__((naked)) void reads_the_counter(void) { __asm__("mrs x17, cntvct_el0\n ret"); }

__attribute__((naked)) void asks_the_kernel(void) {
    __asm__("mov x16, x0\n"
            "mov x17, x8\n"
            "mov x8, #178\n"
            "svc #0\n"
            "mov x0, x16\n"
            "mov x8, x17\n"
            "ret");
}

__attribute__((naked)) void jumps_back_after_changing_every_register(void) {
    __asm__("stp x29, x30, [sp, #-272]!\n"
            "add x0, sp, #16\n"
            "bl setjmp\n"
            "cbnz w0, 1f\n"
            SET_REGISTERS_FROM("0x5000")
            "add x0, sp, #16\n"
            "mov x1, #1\n"
            "bl longjmp\n"
            "1: ldp x29, x30, [sp], #272\n"
            "ret");
}

enum { WORDS_PER_FRAME = 128, FRAMES = 45, FARTHER_THAN_A_REGION_REACHES = 2048 };

static int values_lost_with_frames_below(int frames);

__attribute__((noinline, aligned(FARTHER_THAN_A_REGION_REACHES))) static int values_lost_one_frame_deeper(int frames) {
    int lost = values_lost_with_frames_below(frames - 1);
    __asm__ volatile("");
    return lost;
}

__attribute__((noinline, aligned(FARTHER_THAN_A_REGION_REACHES))) static int values_lost_with_frames_below(int frames) {
    volatile long frame[WORDS_PER_FRAME];
    for (int n = 0; n < WORDS_PER_FRAME; n++) frame[n] = frames * WORDS_PER_FRAME + n;
    int lost = frames ? values_lost_one_frame_deeper(frames) : registers_lost_by_calling(does_nothing, 200, 0);
    for (int n = 0; n < WORDS_PER_FRAME; n++) lost += frame[n] != frames * WORDS_PER_FRAME + n;
    return lost;
}

static volatile struct { int first_handled, second_handled, running, most_running, values_lost; } handlers;

int times_first_handler_ran(void) { return handlers.first_handled; }
int times_second_handler_ran(void) { return handlers.second_handled; }
int most_handlers_running_at_once(void) { return handlers.most_running; }
int values_lost_inside_handlers(void) { return handlers.values_lost; }

static void handle(volatile int *handled) {
    int running = ++handlers.running;
    if (running > handlers.most_running) handlers.most_running = running;
    handlers.values_lost += values_lost_with_frames_below(FRAMES);
    handlers.running--;
    ++*handled;
}

__attribute__((used)) static void handle_first(void) { handle(&handlers.first_handled); }
__attribute__((used)) static void handle_second(void) { handle(&handlers.second_handled); }

#define CALL_AND_CHANGE_EVERY_REGISTER(function) \
    __asm__("stp x29, x30, [sp, #-16]!\n" \
            "bl " function "\n" \
            SET_REGISTERS_FROM("0x6000") \
            "ldp x29, x30, [sp], #16\n" \
            "ret")

__attribute__((naked)) void first_handler(void) { CALL_AND_CHANGE_EVERY_REGISTER("handle_first"); }
__attribute__((naked)) void second_handler(void) { CALL_AND_CHANGE_EVERY_REGISTER("handle_second"); }
