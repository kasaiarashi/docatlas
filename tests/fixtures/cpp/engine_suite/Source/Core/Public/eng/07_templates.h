#pragma once
namespace Eng::Core {
template <typename T, int N = 4>
struct SmallVec {
    T data[N];
    template <typename U> void Push(U&& v);
};
}
