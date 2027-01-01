#pragma once
namespace Eng::Internal {
// Explicitly marked for SDK inside an engine-default module.
class ENG_SDK PublicBridge {
public:
    void Ping();
    ENG_ENGINE_ONLY void DebugHook();
};
struct EngineOnlyData { int raw = 0; };
}
