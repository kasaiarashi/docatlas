#pragma once
#include "demo/ZebraKeys.h"

namespace Demo {

/// Keeps the most recent values in memory.
class DEMO_API Cache {
public:
    /// Stores a value under a key.
    void Put(int key, int value);

    /// Reads a value.
    int Get(int key) const;
};

/// Counts the evictions. For the maintainers only.
class DEMO_INTERNAL ZebraEvictor {
public:
    /// Removes the oldest value.
    void ZebraEvict();
};

}  // namespace Demo
