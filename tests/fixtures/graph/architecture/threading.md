---
title: Threading
when: you call Atlas from more than one thread
tags: [architecture, threads]
nav_order: 2
audience: public
---

# Threading

One thread owns a [Client](../api/Atlas.Net.Client.md). The receive callback runs on that thread.

> [!CAUTION]
> Two threads that call `Send` on one client corrupt the queue.

## Rules

- Create and close a client on the same thread.
  - A worker thread can own a client.
- Do not block in the callback.
