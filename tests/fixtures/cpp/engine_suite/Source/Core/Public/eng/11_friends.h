#pragma once
namespace Eng::Core {
class Pair {
    int a_ = 0;
    friend bool operator==(const Pair&, const Pair&) = default;
    friend void SwapPair(Pair& x, Pair& y) noexcept {}
    friend class Widget;
};
}
