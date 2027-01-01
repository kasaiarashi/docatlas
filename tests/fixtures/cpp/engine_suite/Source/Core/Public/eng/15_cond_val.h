#pragma once
namespace Eng::Core {
inline constexpr bool kShipping =
#if defined(ENG_SHIPPING)
    true;
#else
    false;
#endif
}
