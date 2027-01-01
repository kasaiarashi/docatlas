#pragma once
#include "eng/07_templates.h"
namespace Eng::Core {
template <> struct SmallVec<void, 0> { bool empty = true; };
}
