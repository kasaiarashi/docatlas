---
title: Architecture overview
when: you need to know which module owns a feature
tags: [architecture]
nav_order: 1
audience: public
---

# Architecture overview

| Module | Content |
| --- | --- |
| Core | [Result](../api/Atlas.Result.md), [ErrorCode](../api/Atlas.ErrorCode.md), checks |
| Math | [Vector3](../api/Atlas.Math.Vector3.md) |
| Net | [Client](../api/Atlas.Net.Client.md), [Packet](../api/Atlas.Net.Packet.md) |

## Dependencies

`Net` uses `Core`. `Math` uses `Core`. Nothing uses `Net`.

See also [Threading](threading.md).
