#pragma once

#include "types.h"
#include <functional>

namespace Demo::Core {

/// Adds two integers.
int Add(int a, int b);

/// Adds two floats.
float Add(float a, float b);

/// C-style void parameter list.
void ResetAll(void);

/// C varargs logging.
void LogFormat(const char* fmt, ...);

/// Trailing return type.
auto Multiply(int a, int b) -> double;

/// Operator overload.
Vec3 operator+(const Vec3& a, const Vec3& b);

class Service {
public:
    explicit Service(int id);
    ~Service();
    Service(const Service&) = delete;
    Service& operator=(Service&&) noexcept = default;

    static constexpr int Version() noexcept { return 1; }
    virtual void Start() = 0;

    /// Gets the mutable or const buffer.
    int& Value();
    const int& Value() const;

    explicit operator bool() const noexcept;
    int operator[](int index) const;

    void SetCallback(std::function<void(int index)> cb);
    void CopyPos(const float position[3]);

    void (*onEvent)(int code) = nullptr;

    friend class Endpoint;
    friend void ExternalFriend(const Service& s);

private:
    friend bool operator==(const Service& a, const Service& b) = default;
    friend void SwapServices(Service& a, Service& b) noexcept {}
};

// Out-of-class member definition: must be ignored.
inline void Endpoint::Close() {}

}
