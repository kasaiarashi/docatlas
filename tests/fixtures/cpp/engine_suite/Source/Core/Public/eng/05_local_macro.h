#pragma once
#define ENG_HANDLE(Name) \
    struct Name { unsigned int index = 0; }
namespace Eng::RHI {
ENG_HANDLE(BufferHandle); // GPU buffer handle
ENG_HANDLE(ShaderHandle); // GPU shader handle
}
#undef ENG_HANDLE
