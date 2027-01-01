---
title: Write and read packets
when: you send data or design a message
tags: [network, packet]
nav_order: 3
audience: public
---

# Write and read packets

A [Packet](../api/Atlas.Net.Packet.md) is a block of bytes with a [type](../api/Atlas.Net.PacketType.md).

## Write

```cpp
Atlas::Net::Packet packet;
packet.Write(42);
client.Send(packet);
```

## Limits

| Limit | Value |
| :--- | ---: |
| Largest packet | 1200 bytes |
| Packets in the queue | 256 |

A larger message needs the fragments of [the wire protocol](../architecture/systems/protocol.md).[^mtu]

[^mtu]: 1200 bytes fit into one datagram on common networks.
