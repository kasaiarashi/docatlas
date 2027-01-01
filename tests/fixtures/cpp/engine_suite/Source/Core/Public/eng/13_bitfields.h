#pragma once
namespace Eng::Core {
struct PackedHeader {
    unsigned int version : 4;
    unsigned int flags : 12;
};
}
