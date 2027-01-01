---
title: Install Atlas
when: you add Atlas to a project
tags: [setup, build]
nav_order: 1
audience: public
---

# Install Atlas

1. Copy `include/` and `lib/` into your project.
2. Link `atlas_net`.
3. Check the version with [ATLAS_VERSION_MAJOR](../api/ATLAS_VERSION_MAJOR.md).

```sh
cmake --build build --target atlas_net
```

> [!NOTE]
> A release build removes the checks of [ATLAS_CHECK](../api/ATLAS_CHECK.md).

Then [open a connection](connect.md).
