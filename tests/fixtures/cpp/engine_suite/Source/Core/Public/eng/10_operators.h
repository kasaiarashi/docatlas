#pragma once
namespace Eng::Core {
struct Handle {
    int id = 0;
    explicit operator bool() const { return id != 0; }
    bool operator==(const Handle& o) const = default;
};
}
