---
symbol: Atlas::ErrorCode
kind: enum
module: Core
header: atlas/core/Result.h
audience: public
hash: 0b42ea0cb205a336f32dec60751a614d7d0e13451359c618a3dd09f74d5b49bd
needs-review: false
---

# Atlas::ErrorCode

<!-- BEGIN GENERATED: signature -->
```cpp
enum class ErrorCode : uint8_t
```
<!-- END GENERATED: signature -->

<!-- BEGIN GENERATED: comment -->
The reason of a failed call.
<!-- END GENERATED: comment -->

<!-- BEGIN HUMAN: Atlas::ErrorCode -->
<!-- END HUMAN: Atlas::ErrorCode -->

## Members

<!-- BEGIN GENERATED: members -->
### Atlas::ErrorCode::None

```cpp
None = 0
```

### Atlas::ErrorCode::Timeout

```cpp
Timeout
```

The peer did not answer in time.

### Atlas::ErrorCode::Closed

```cpp
Closed
```

### Atlas::ErrorCode::Corrupt

```cpp
Corrupt
```

The checksum of a packet is wrong.
<!-- END GENERATED: members -->

## Member Documentation

### Atlas::ErrorCode::None

<!-- BEGIN HUMAN: Atlas::ErrorCode::None -->
<!-- END HUMAN: Atlas::ErrorCode::None -->

### Atlas::ErrorCode::Timeout

<!-- BEGIN HUMAN: Atlas::ErrorCode::Timeout -->
<!-- END HUMAN: Atlas::ErrorCode::Timeout -->

### Atlas::ErrorCode::Closed

<!-- BEGIN HUMAN: Atlas::ErrorCode::Closed -->
<!-- END HUMAN: Atlas::ErrorCode::Closed -->

### Atlas::ErrorCode::Corrupt

<!-- BEGIN HUMAN: Atlas::ErrorCode::Corrupt -->
<!-- END HUMAN: Atlas::ErrorCode::Corrupt -->
