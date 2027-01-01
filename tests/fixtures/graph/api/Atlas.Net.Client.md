---
symbol: Atlas::Net::Client
kind: class
module: Net
header: atlas/net/Client.h
audience: public
hash: 1987a6c3f3058ce77c9cf2da9309ac8d00befc49c6405598d0b08c4c949a80e3
needs-review: false
---

# Atlas::Net::Client

<!-- BEGIN GENERATED: signature -->
```cpp
class Client : public Endpoint
```
<!-- END GENERATED: signature -->

<!-- BEGIN GENERATED: comment -->
A connection to one server. Create it on the main thread.
<!-- END GENERATED: comment -->

<!-- BEGIN HUMAN: Atlas::Net::Client -->
One client owns one socket. See the [connection guide](../guides/connect.md) for the whole flow.
<!-- END HUMAN: Atlas::Net::Client -->

## Nested Types

<!-- BEGIN GENERATED: nested -->
- [`Stats`](Atlas.Net.Client.Stats.md)
<!-- END GENERATED: nested -->

## Members

<!-- BEGIN GENERATED: members -->
### Atlas::Net::Client::Client(const ClientOptions&)

```cpp
explicit Client(const ClientOptions& options);
```

### Atlas::Net::Client::~Client()

```cpp
~Client() override;
```

### Atlas::Net::Client::Connect(std::string_view, uint16_t, int)

```cpp
Result<void> Connect(std::string_view host, uint16_t port, int timeoutMs = 5000);
```

Connects and waits for the handshake.

### Atlas::Net::Client::Send(const Packet&)

```cpp
bool Send(const Packet& packet);
```

Sends one packet. Returns false when the queue is full.

### Atlas::Net::Client::Send(const uint8_t*, size_t)

```cpp
bool Send(const uint8_t* bytes, size_t size);
```

### Atlas::Net::Client::SetOnReceive(std::function<void(const Packet&)>)

```cpp
void SetOnReceive(std::function<void(const Packet& packet)> callback);
```

### Atlas::Net::Client::OnClosed(ErrorCode)

```cpp
virtual void OnClosed(ErrorCode reason);
```

Override it to react to a closed connection.

### Atlas::Net::Client::InjectLoss(float)

```cpp
void InjectLoss(float ratio);
```

Drops packets for a test.
<!-- END GENERATED: members -->

## Member Documentation

### Atlas::Net::Client::Client(const ClientOptions&)

<!-- BEGIN HUMAN: Atlas::Net::Client::Client(const ClientOptions&) -->
| Parameter | Description |
| --- | --- |
| `options` | |
<!-- END HUMAN: Atlas::Net::Client::Client(const ClientOptions&) -->

### Atlas::Net::Client::~Client()

<!-- BEGIN HUMAN: Atlas::Net::Client::~Client() -->
<!-- END HUMAN: Atlas::Net::Client::~Client() -->

### Atlas::Net::Client::Connect(std::string_view, uint16_t, int)

<!-- BEGIN HUMAN: Atlas::Net::Client::Connect(std::string_view, uint16_t, int) -->
Blocks the calling thread for at most `timeoutMs`.

| Parameter | Description |
| --- | --- |
| `host` | A name or an address. |
| `port` | The UDP port of the server. |
| `timeoutMs` | |
<!-- END HUMAN: Atlas::Net::Client::Connect(std::string_view, uint16_t, int) -->

### Atlas::Net::Client::Send(const Packet&)

<!-- BEGIN HUMAN: Atlas::Net::Client::Send(const Packet&) -->
| Parameter | Description |
| --- | --- |
| `packet` | |
<!-- END HUMAN: Atlas::Net::Client::Send(const Packet&) -->

### Atlas::Net::Client::Send(const uint8_t*, size_t)

<!-- BEGIN HUMAN: Atlas::Net::Client::Send(const uint8_t*, size_t) -->
| Parameter | Description |
| --- | --- |
| `bytes` | |
| `size` | |
<!-- END HUMAN: Atlas::Net::Client::Send(const uint8_t*, size_t) -->

### Atlas::Net::Client::SetOnReceive(std::function<void(const Packet&)>)

<!-- BEGIN HUMAN: Atlas::Net::Client::SetOnReceive(std::function<void(const Packet&)>) -->
| Parameter | Description |
| --- | --- |
| `callback` | |
<!-- END HUMAN: Atlas::Net::Client::SetOnReceive(std::function<void(const Packet&)>) -->

### Atlas::Net::Client::OnClosed(ErrorCode)

<!-- BEGIN HUMAN: Atlas::Net::Client::OnClosed(ErrorCode) -->
| Parameter | Description |
| --- | --- |
| `reason` | |
<!-- END HUMAN: Atlas::Net::Client::OnClosed(ErrorCode) -->

### Atlas::Net::Client::InjectLoss(float)

<!-- BEGIN HUMAN: Atlas::Net::Client::InjectLoss(float) -->
| Parameter | Description |
| --- | --- |
| `ratio` | |
<!-- END HUMAN: Atlas::Net::Client::InjectLoss(float) -->
