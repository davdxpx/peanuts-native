#pragma once
// macOS desktop replay: the futex operations vka_enc.c names; desktop_compat_apple.h carries them out.
// In its own include directory, searched on macOS only, so it never stands in for the real header on Linux.
#define FUTEX_WAIT 0
#define FUTEX_WAKE 1
#define FUTEX_PRIVATE_FLAG 128
#define FUTEX_WAIT_PRIVATE (FUTEX_WAIT | FUTEX_PRIVATE_FLAG)
#define FUTEX_WAKE_PRIVATE (FUTEX_WAKE | FUTEX_PRIVATE_FLAG)
