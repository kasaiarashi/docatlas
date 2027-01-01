#pragma once
namespace Eng::Core {
template <typename T>
concept Hashable = requires(T a) { sizeof(a); };
}
