// Optional build-time compiler and offline validator for the Mac and Linux.
// Hosts with D3DMetal may have a native DXC library but no dxc executable.
// COM interface layout and identifiers follow Microsoft's public dxcapi.h.
// Use only a trusted local library explicitly chosen by the builder.
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <dlfcn.h>
#include <fstream>
#include <iterator>
#include <iostream>
#include <memory>
#include <string>

namespace {
using Status = std::int32_t;
struct Id {
    std::uint32_t a;
    std::uint16_t b, c;
    std::uint8_t d[8];
};
static_assert(sizeof(Id) == 16 && sizeof(wchar_t) == 4);
constexpr Id compiler_id{0x73e22d93, 0xe6ce, 0x47f3, {0xb5,0xbf,0xf0,0x66,0x4f,0x39,0xc1,0xb0}};
constexpr Id compiler3_id{0x228b4687, 0x5a6a, 0x4730, {0x90,0x0c,0x97,0x02,0xb2,0x20,0x3f,0x54}};
constexpr Id result_id{0x58346cda, 0xdde7, 0x4497, {0x94,0x61,0x6f,0x87,0xaf,0x5e,0x06,0x59}};

constexpr Id validator_id{0x8ca3e215,0xf728,0x4cf3,{0x8c,0xdd,0x88,0xaf,0x91,0x75,0x87,0xa1}};
constexpr Id validator_interface{0xa6e82bd2,0x1fd7,0x4826,{0x98,0x11,0x28,0x57,0xe7,0x97,0xf4,0x9a}};
constexpr Id blob_id{0x8ba5fb08,0x5195,0x40e2,{0xac,0x58,0x0d,0x98,0x9c,0x3a,0x01,0x02}};
constexpr Id unknown_id{0,0,0,{0xc0,0,0,0,0,0,0,0x46}};

struct Source {
    const void *data;
    std::size_t length;
    std::uint32_t encoding;
};

// COM C ABI. Use the actual interface pointers returned by the library,
// with only the vtable prefixes we need. Do not let the host compiler
// devirtualize calls into classes it cannot see.
struct UnknownMethods {
    Status (*query)(void *, const Id *, void **);
    unsigned long (*retain)(void *);
    unsigned long (*release)(void *);
};
struct BlobMethods {
    UnknownMethods base;
    void *(*data)(void *);
    std::size_t (*size)(void *);
};
struct Blob { const BlobMethods *methods; };
struct ResultMethods {
    UnknownMethods base;
    Status (*status)(void *, Status *);
    Status (*object)(void *, Blob **);
    Status (*diagnostics)(void *, Blob **);
};
struct Result { const ResultMethods *methods; };
struct ValidatorMethods {
    UnknownMethods base;
    Status (*validate)(void *, Blob *, std::uint32_t, Result **);
};
struct Validator { const ValidatorMethods *methods; };
struct CompilerMethods {
    UnknownMethods base;
    Status (*compile)(void *, const Source *, const wchar_t **, std::uint32_t,
                      void *, const Id *, void **);
};
struct Compiler { const CompilerMethods *methods; };
using Create = Status (*)(const Id *, const Id *, void **);
struct Release {
    template<class T> void operator()(T *p) const { p->methods->base.release(p); }
};
template<class T> using Owned = std::unique_ptr<T, Release>;

int fail(const char *what) {
    std::fprintf(stderr, "Causeway DXC: %s\n", what);
    return 1;
}
// A non-owning IDxcBlob valid for the entire synchronous validation
// including destruction of the result and validator. No compiler or
// allocator methods are needed from a standalone validation library.
struct Input {
    Blob blob;
    void *data;
    std::size_t size;
};

const BlobMethods input_methods{
    {
        [](void *self, const Id *id, void **ptr) -> Status {
            if (!std::memcmp(id, &unknown_id, sizeof(Id)) || !std::memcmp(id, &blob_id, sizeof(Id))) {
                *ptr = self;
                return 0;
            }
            *ptr = nullptr;
            return static_cast<Status>(0x80004002u);
        },
        [](void *) { return 1ul; },
        [](void *) { return 1ul; }
    },
    [](void *self) { return static_cast<Input *>(self)->data; },
    [](void *self) { return static_cast<Input *>(self)->size; },
};

int validate(Create create) {
    std::string bytes(std::istreambuf_iterator<char>{std::cin}, {});
    if (std::cin.bad() || bytes.empty()) return fail("cannot read DXIL");
    Input input{{&input_methods}, bytes.data(), bytes.size()};
    void *raw = nullptr;
    const auto created = create(&validator_id, &validator_interface, &raw);
    Owned<Validator> validator(static_cast<Validator *>(raw));
    if (created < 0 || !validator) return fail("the library cannot create IDxcValidator");
    Result *operation = nullptr;
    const auto checked = validator->methods->validate(validator.get(), &input.blob, 0, &operation);
    Owned<Result> result(operation);
    if (checked < 0 || !result) return fail("validation call failed");
    Status status = -1;
    if (result->methods->status(result.get(), &status) >= 0 && status >= 0) return 0;
    Blob *messages = nullptr;
    result->methods->diagnostics(result.get(), &messages);
    Owned<Blob> diagnostics(messages);
    if (diagnostics && diagnostics->methods->size(diagnostics.get()))
        std::fwrite(diagnostics->methods->data(diagnostics.get()), 1, diagnostics->methods->size(diagnostics.get()), stderr);
    return fail("validation failed");
}
} // namespace

int main(int argc, char **argv) {
    // The exact invocation made by the offline translator. Only validate
    // stdin. Never open a caller-provided output in this mode.
    const bool check = argc == 4 && !std::strcmp(argv[1], "/dev/stdin") &&
        !std::strcmp(argv[2], "-o") && !std::strcmp(argv[3], "/dev/null");
    if (!check && (argc != 9 || std::strcmp(argv[1], "-T") || std::strcmp(argv[2], "cs_6_0") ||
        std::strcmp(argv[3], "-E") || std::strcmp(argv[4], "main") ||
        std::strcmp(argv[5], "-O3") || std::strcmp(argv[6], "-Fo")))
        return fail("expected -T cs_6_0 -E main -O3 -Fo OUTPUT INPUT or /dev/stdin -o /dev/null");
    const char *library = std::getenv("CAUSEWAY_DXC_LIBRARY");
    if (!library || *library != '/') return fail("set CAUSEWAY_DXC_LIBRARY to a trusted absolute path");
    // Keep the module loaded until this short-lived process exits.
    void *module = dlopen(library, RTLD_NOW | RTLD_LOCAL);
    if (!module) return fail(dlerror());
    const auto create = reinterpret_cast<Create>(dlsym(module, "DxcCreateInstance"));
    if (!create) return fail("missing DxcCreateInstance");
    if (check) return validate(create);
    std::ifstream input(argv[8], std::ios::binary);
    if (!input) return fail("cannot open input");
    const std::string text(std::istreambuf_iterator<char>{input}, {});
    if (input.bad() || text.empty()) return fail("cannot read input");
    void *instance = nullptr;
    const auto created = create(&compiler_id, &compiler3_id, &instance);
    Owned<Compiler> compiler(static_cast<Compiler *>(instance));
    if (created < 0 || !compiler) return fail("cannot create IDxcCompiler3");
    const Source source{text.data(), text.size(), 65001};
    const wchar_t *options[] = {L"-T", L"cs_6_0", L"-E", L"main", L"-O3"};
    void *raw = nullptr;
    const auto compiled = compiler->methods->compile(compiler.get(), &source, options,
        std::size(options), nullptr, &result_id, &raw);
    Owned<Result> result(static_cast<Result *>(raw));
    if (compiled < 0 || !result) return fail("compiler call failed");
    Blob *messages = nullptr;
    result->methods->diagnostics(result.get(), &messages);
    Owned<Blob> diagnostics(messages);
    if (diagnostics && diagnostics->methods->size(diagnostics.get()))
        std::fwrite(diagnostics->methods->data(diagnostics.get()), 1, diagnostics->methods->size(diagnostics.get()), stderr);
    Status status = -1;
    if (result->methods->status(result.get(), &status) < 0 || status < 0) return fail("compilation failed");
    Blob *code = nullptr;
    const auto extracted = result->methods->object(result.get(), &code);
    Owned<Blob> object(code);
    if (extracted < 0 || !object || !object->methods->size(object.get())) return fail("no compiled object");
    std::ofstream output(argv[7], std::ios::binary | std::ios::trunc);
    output.write(static_cast<const char *>(object->methods->data(object.get())), object->methods->size(object.get()));
    output.close();
    return output ? 0 : fail("cannot write output");
}
