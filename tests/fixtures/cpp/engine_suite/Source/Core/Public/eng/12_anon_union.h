#pragma once
namespace Eng::Core {
struct VariantWord {
    union {
        int asInt;
        float asFloat;
    };
};
}
