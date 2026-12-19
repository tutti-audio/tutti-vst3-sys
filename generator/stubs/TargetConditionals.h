// Stand-in for <TargetConditionals.h> (Apple): the macros fplatform.h reads. The bindings are for
// macOS, so TARGET_OS_IPHONE is 0.
#pragma once
#define TARGET_OS_MAC 1
#define TARGET_OS_IPHONE 0
#if defined (__x86_64__)
#define TARGET_CPU_X86_64 1
#else
#define TARGET_CPU_X86_64 0
#endif
#define TARGET_CPU_X86 0
#if defined (__aarch64__)
#define TARGET_CPU_ARM64 1
#else
#define TARGET_CPU_ARM64 0
#endif
#define TARGET_CPU_ARM 0
