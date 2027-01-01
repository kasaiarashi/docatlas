---
title: Connect to a server
when: you open, use or close a network connection
tags: [network, client]
nav_order: 2
audience: public
---

# Connect to a server

Create a [Client](../api/Atlas.Net.Client.md) with [ClientOptions](../api/Atlas.Net.ClientOptions.md) and call
[Connect](../api/Atlas.Net.Client.md#atlas-net-client-connect-std-string-view-uint16-t-int).

```cpp
Atlas::Net::Client client({.name = "demo"});
if (!client.Connect("localhost", 7777)) {
    return 1; // see the error table
}
```

## Handle errors

`Connect` returns a [Result](../api/Atlas.Result.md). The codes are in [Error codes](../reference/error-codes.md).

> [!WARNING]
> Do not call `Connect` on the render thread. It waits for the handshake.

## Close

Call `Close` of the [Endpoint](../api/Atlas.Net.Endpoint.md). The destructor also closes the connection.
