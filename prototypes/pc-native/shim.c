#include <windows.h>
#include <stdlib.h>

/* Minimal MSVC CRT symbols required by Microsoft's WebView2LoaderStatic.lib. */
_Thread_local int _Init_thread_epoch = -1;
unsigned long long __security_cookie = 0x2B992DDFA232ULL;

void __security_check_cookie(unsigned long long cookie) {
    if (cookie != __security_cookie) abort();
}

void _Init_thread_header(int *guard) {
    for (;;) {
        int value = __atomic_load_n(guard, __ATOMIC_ACQUIRE);
        if (value == 0) {
            int expected = 0;
            if (__atomic_compare_exchange_n(guard, &expected, -1, 0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE))
                return;
        } else if (value == -1) {
            Sleep(1);
        } else {
            return;
        }
    }
}

void _Init_thread_footer(int *guard) {
    __atomic_store_n(guard, 1, __ATOMIC_RELEASE);
    _Init_thread_epoch = 1;
}
