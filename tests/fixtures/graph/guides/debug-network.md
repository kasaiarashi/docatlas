---
title: Debug the network
when: a connection fails or loses packets
tags: [network, debug]
nav_order: 6
audience: internal
---

# Debug the network

Call `InjectLoss` of the [Client](../api/Atlas.Net.Client.md) to drop packets. Compare the
[Stats](../api/Atlas.Net.Client.Stats.md) of both sides.

> [!IMPORTANT]
> This page and `InjectLoss` are internal. A public build must not contain them.

Read the header with [PacketHeader](../api/Atlas.Net.PacketHeader.md).
