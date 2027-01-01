// Copyright (c) 2026 docatlas contributors.
// SPDX-License-Identifier: MIT
#pragma once

#include <cstdint>

namespace {
int HiddenHelper();
}

namespace Demo::InternalDetail {
struct ShouldBeSkipped {
    int x = 0;
};
}

namespace Demo::Core {

/// Forward comment inherited by the definition.
class Endpoint;

/// Standalone opaque handle (stays as forward declaration).
struct OpaqueHandle;

class Endpoint {
public:
    virtual ~Endpoint() = default;
    void Close();

protected:
    virtual void OnClosed(int code);

private:
    int secret_ = 0;
};

/**
 * A network client with nested types and an anonymous union.
 *
 * Supports public and protected members.
 */
class Client : public Endpoint {
public:
    struct Stats {
        uint64_t sent = 0;
        uint64_t received = 0;
    };

    union {
        uint32_t rawFlags;
        uint16_t lowFlags;
    };

#if defined(DEMO_EXTRA)
protected:
#endif
    void AfterIfProtected();

private:
    struct PrivateNested {
        int hidden = 0;
    };
    int privateField_ = 0;
};

//! Color channels.
enum class Color : uint8_t {
    Red = 0,   // Primary red
               // channel value
    Green = 1,
    Blue = 2,
};

enum LegacyMode {
    ModeFast = 0,
    ModeSafe = 1,
};

union PacketPayload {
    int32_t i;
    float f;
};

struct InlineRecord {
    int id = 0;
} g_inlineRecord;

struct Vec3 {
    float x = 0.0f, y = 0.0f, z = 0.0f;
};

}
