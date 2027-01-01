#pragma once
namespace Eng::Core {
enum class Stage : unsigned char {
    Init = 0,
#if defined(ENG_EDITOR)
    EditorTick = 1,
#endif
    Shutdown = 2,
};
}
