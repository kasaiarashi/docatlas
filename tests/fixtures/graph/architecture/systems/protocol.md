---
title: Wire protocol
when: you change the format of a packet on the wire
tags: [network, protocol]
audience: internal
---

# Wire protocol

Each datagram starts with a [PacketHeader](../../api/Atlas.Net.PacketHeader.md).

## Fragments

A message above 1200 bytes is split. Each fragment has its own header.

## Checksum

A wrong checksum gives `Corrupt` of [ErrorCode](../../api/Atlas.ErrorCode.md).
