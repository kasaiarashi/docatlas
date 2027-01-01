#pragma once

#include <type_traits>

#define DEMO_HEADER_H 1
#define _DEMO_PRIVATE 1

#define DEMO_LOCAL_HANDLE(Name) \
    struct Name { int id = 0; }

namespace Demo::Core {

/// Generic container.
template <typename T>
class Box {
public:
    Box(T v);
    template <typename... Args>
    void Emplace(Args&&... args);
};

// Deduction guide: must be ignored.
template <typename T>
Box(T) -> Box<T>;

/// Void specialization.
template <>
struct Box<void> {
    bool empty = true;
};

/// Arithmetic concept.
template <typename T>
concept Numeric = std::is_arithmetic_v<T>;

using Byte = unsigned char;
typedef void (*RawCallback)(int);

struct DerivedAlias : Endpoint {
    using Endpoint::Close;
};

using namespace std;
using enum Color;
static_assert(sizeof(int) >= 4, "int size");

inline constexpr float kPi = 3.14159f;
const int kMaxRetries = 5;
const char* g_appName = "demo";
int g_counter = 0;

constexpr bool kConditionalFlag =
#if defined(DEMO_DEBUG)
    true;
#else
    false;
#endif

inline const auto kLambdaVal = [](int x) { return x + 1; };

inline constexpr int kLongTable[] = {
    1,
    2,
    3,
    4,
    5,
    6,
    7,
    8,
    9,
};

DEMO_LOCAL_HANDLE(TextureHandle); // GPU texture handle

}

#undef DEMO_LOCAL_HANDLE

/// Checks an invariant.
#define DEMO_CHECK(expr) ((void)(expr))

// Platform-selected macro comment.
#if defined(_WIN32)
#define DEMO_PLATFORM_TAG 1
#else
#define DEMO_PLATFORM_TAG 2
#endif

#define DEMO_TEMP_MACRO 42
#undef DEMO_TEMP_MACRO
