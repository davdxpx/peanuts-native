// hle_audio.c built for Linux as if for Android (stubbed AAudio, -Istub_aaudio): the prelude and NDK stand-ins t_audio_spsc and t_output_stream share (t_audio_feed keeps its own copy)
#include <stdbool.h>
#include "../hle.h"
// the take-overs' trampolines are arm64 assembly and a section table: on Linux they are plain functions nothing calls
#undef HLE_FORCE
#undef HLE_FORCE_BIG
#define HLE_FORCE(mangled, why, ret, cname, ...) static ret cname(__VA_ARGS__) __attribute__((unused)); static ret cname(__VA_ARGS__)
#define HLE_FORCE_BIG HLE_FORCE
#include <semaphore.h>
#include <time.h>
plat_sem_t *plat_sem_create(long v) { sem_t *s = malloc(sizeof *s); sem_init(s, 0, (unsigned)v); return (plat_sem_t *)s; }
void plat_sem_signal(plat_sem_t *s) { if (s) sem_post((sem_t *)s); }
int plat_sem_wait_ns(plat_sem_t *s, int64_t ns) {
    if (!s) return -1;
    if (ns < 0) return sem_wait((sem_t *)s) ? -1 : 0;
    struct timespec t; clock_gettime(CLOCK_REALTIME, &t);
    t.tv_sec += ns / 1000000000; t.tv_nsec += ns % 1000000000;
    if (t.tv_nsec >= 1000000000) { t.tv_sec++; t.tv_nsec -= 1000000000; }
    return sem_timedwait((sem_t *)s, &t) ? -1 : 0;
}
void plat_sem_destroy(plat_sem_t *s) { if (s) { sem_destroy((sem_t *)s); free(s); } }
void *dm_bigstack_caller(void *ra) { return ra; }
#include "../hle_audio.c"

// the NDK's calls the stream's open and close reach; no test starts a stream
aaudio_result_t AAudio_createStreamBuilder(AAudioStreamBuilder **b) { (void)b; return -1; }
const char *AAudio_convertResultToText(aaudio_result_t r) { (void)r; return "stub"; }
const char *AAudio_convertStreamStateToText(aaudio_stream_state_t s) { (void)s; return "stub"; }
void AAudioStreamBuilder_setDirection(AAudioStreamBuilder *b, int v) { (void)b; (void)v; }
void AAudioStreamBuilder_setPerformanceMode(AAudioStreamBuilder *b, int v) { (void)b; (void)v; }
void AAudioStreamBuilder_setSharingMode(AAudioStreamBuilder *b, int v) { (void)b; (void)v; }
void AAudioStreamBuilder_setFormat(AAudioStreamBuilder *b, int v) { (void)b; (void)v; }
void AAudioStreamBuilder_setChannelCount(AAudioStreamBuilder *b, int v) { (void)b; (void)v; }
void AAudioStreamBuilder_setSampleRate(AAudioStreamBuilder *b, int v) { (void)b; (void)v; }
void AAudioStreamBuilder_setUsage(AAudioStreamBuilder *b, int v) { (void)b; (void)v; }
void AAudioStreamBuilder_setContentType(AAudioStreamBuilder *b, int v) { (void)b; (void)v; }
void AAudioStreamBuilder_setDataCallback(AAudioStreamBuilder *b, AAudioStream_dataCallback f, void *c) { (void)b; (void)f; (void)c; }
void AAudioStreamBuilder_setErrorCallback(AAudioStreamBuilder *b, AAudioStream_errorCallback f, void *c) { (void)b; (void)f; (void)c; }
aaudio_result_t AAudioStreamBuilder_openStream(AAudioStreamBuilder *b, AAudioStream **s) { (void)b; (void)s; return -1; }
aaudio_result_t AAudioStreamBuilder_delete(AAudioStreamBuilder *b) { (void)b; return 0; }
aaudio_result_t AAudioStream_close(AAudioStream *s) { (void)s; return 0; }
aaudio_result_t AAudioStream_requestStart(AAudioStream *s) { (void)s; return 0; }
aaudio_result_t AAudioStream_requestStop(AAudioStream *s) { (void)s; return 0; }
int32_t AAudioStream_getBufferCapacityInFrames(AAudioStream *s) { (void)s; return 0; }
int32_t AAudioStream_getDeviceId(AAudioStream *s) { (void)s; return 0; }
int32_t AAudioStream_getFramesPerBurst(AAudioStream *s) { (void)s; return 0; }
int32_t AAudioStream_getPerformanceMode(AAudioStream *s) { (void)s; return 0; }
int32_t AAudioStream_getSampleRate(AAudioStream *s) { (void)s; return 0; }
int32_t AAudioStream_getSharingMode(AAudioStream *s) { (void)s; return 0; }
aaudio_stream_state_t AAudioStream_getState(AAudioStream *s) { (void)s; return 0; }
aaudio_result_t AAudioStream_setBufferSizeInFrames(AAudioStream *s, int32_t n) { (void)s; return n; }
aaudio_result_t AAudioStream_waitForStateChange(AAudioStream *s, aaudio_stream_state_t i, aaudio_stream_state_t *o, int64_t t) { (void)s; (void)i; (void)o; (void)t; return -1; }
