#pragma once
// macOS (MoltenVK) desktop lane: the Linux / Bionic calls the replay's C makes, on Darwin.
// Included from desktop_compat.h, which build.rs force-includes into every C unit, before
// any other system header. Linux builds never include this file.
#if !defined(_DARWIN_C_SOURCE)
#define _DARWIN_C_SOURCE 1
#endif
#if !defined(_XOPEN_SOURCE)
#define _XOPEN_SOURCE 700   // <ucontext.h> refuses to declare its types without it
#endif
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <sys/socket.h>
#include <sys/types.h>

// Threads: Darwin names only the calling thread, and has no gettid.
#define pthread_setname_np(thread, name) pthread_setname_np(name)
static inline int gettid(void) {
    uint64_t t = 0;
    pthread_threadid_np(NULL, &t);
    return (int)t;
}
int getpagesize(void);   // in <unistd.h>, hidden by _XOPEN_SOURCE

// CPU affinity: Darwin has none; the caller's failure path runs.
typedef struct { uint64_t bits; } cpu_set_t;
#define CPU_ZERO(s) ((s)->bits = 0)
#define CPU_SET(c, s) ((s)->bits |= (uint64_t)1 << (c))
#define CPU_ISSET(c, s) (((s)->bits >> (c)) & 1)
static inline int sched_setaffinity(int pid, size_t n, const cpu_set_t *s) {
    (void)pid; (void)n; (void)s;
    errno = ENOSYS;
    return -1;
}

// Files: 64-bit offsets are the default; the write-back and cache hints are advisory.
typedef off_t off64_t;
#define SYNC_FILE_RANGE_WAIT_BEFORE 1
#define SYNC_FILE_RANGE_WRITE 2
#define SYNC_FILE_RANGE_WAIT_AFTER 4
static inline int sync_file_range(int fd, off64_t off, off64_t n, unsigned flags) {
    (void)fd; (void)off; (void)n; (void)flags;
    return 0;
}
#define POSIX_FADV_DONTNEED 4
static inline int posix_fadvise(int fd, off_t off, off_t n, int advice) {
    (void)fd; (void)off; (void)n; (void)advice;
    return 0;
}
static inline int fallocate(int fd, int mode, off_t off, off_t n) {
    (void)fd; (void)mode; (void)off; (void)n;
    errno = EOPNOTSUPP;
    return -1;
}

// Sockets: no atomic close-on-exec flags (the desktop host never execs).
#define SOCK_CLOEXEC 0
#define MSG_CMSG_CLOEXEC 0
