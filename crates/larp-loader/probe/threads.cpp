// A complete, freestanding Windows test executable. The only import is
// provided by the test host. No CRT, Windows headers or external DLLs.
// The loader maps this as a DLL and binds the import before any calls.
extern "C" {
using word = unsigned int;
static_assert(sizeof(word) == 4 && sizeof(void *) == 8);
typedef void (__stdcall *callback)(void *, word, void *);

__declspec(dllimport) word __stdcall probe_sum(word, word);

#pragma section(".tls", read, write)
#pragma section(".tls$ZZZ", read, write)
__declspec(allocate(".tls")) unsigned char tls_start;
__declspec(thread) static volatile word counter = 17;
__declspec(allocate(".tls$ZZZ")) unsigned char tls_end;
word _tls_index;

// The loader must forward exactly one attach before first use. A fresh
// process thread starts at 27. Each additional worker starts at 37.
static void __stdcall notice(void *module, word reason, void *reserved) {
    (void)module;
    (void)reserved;
    if (reason == 1 || reason == 2) counter += reason * 10;
    else counter = 0;
}

static const callback callbacks[] = { notice, nullptr };
struct tls_directory {
    const unsigned char *start, *end;
    word *index;
    const callback *handlers;
    word zero_fill, characteristics;
};
extern const tls_directory _tls_used = {
    &tls_start, &tls_end, &_tls_index, callbacks, 0, 0
};

// Keeping the entry and the arithmetic separate tests both the original
// PE entry point and a named export after mapping and relocation.
__declspec(dllexport) word __stdcall probe_advance(word increment) {
    word previous = counter;
    counter = probe_sum(previous, increment);
    return previous;
}

word __stdcall entry(void *argument) {
    if (argument || counter != 27) return 1;
    counter = probe_sum(counter, 50);
    return counter == 77 ? 0 : 2;
}

} // extern "C"
