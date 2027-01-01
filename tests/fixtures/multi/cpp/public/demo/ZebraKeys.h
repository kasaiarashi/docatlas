#pragma once

namespace Demo {

/// Signing keys of the cache.
class DEMO_INTERNAL ZebraKeyRing {
public:
    /// Replaces the current key.
    void Rotate();
};

}  // namespace Demo
