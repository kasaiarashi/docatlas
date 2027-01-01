---
symbol: Atlas::Result
kind: class
module: Core
header: atlas/core/Result.h
audience: public
hash: 42a38b4e77597ce09bbfeb59cd51b98357faaab86dde334884661523922d5624
needs-review: true
---

# Atlas::Result

<!-- BEGIN GENERATED: signature -->
```cpp
template <typename T> class Result
```
<!-- END GENERATED: signature -->

<!-- BEGIN GENERATED: comment -->
Holds a value or an error. Use Result\<void> for a call without a value:

- test it with `IsOk`
- then read `Value`
<!-- END GENERATED: comment -->

<!-- BEGIN HUMAN: Atlas::Result -->
<!-- END HUMAN: Atlas::Result -->

## Members

<!-- BEGIN GENERATED: members -->
### Atlas::Result::Result(T)

```cpp
Result(T value);
```

### Atlas::Result::Result(ErrorCode)

```cpp
Result(ErrorCode error);
```

### Atlas::Result::IsOk()

```cpp
[[nodiscard]] bool IsOk() const noexcept;
```

True when the call gave a value.

### Atlas::Result::Value()

```cpp
T& Value();
const T& Value() const;
```

The value. The call must have succeeded.

### Atlas::Result::operator bool()

```cpp
explicit operator bool() const;
```
<!-- END GENERATED: members -->

## Member Documentation

### Atlas::Result::Result(T)

<!-- BEGIN HUMAN: Atlas::Result::Result(T) -->
| Parameter | Description |
| --- | --- |
| `value` | |
<!-- END HUMAN: Atlas::Result::Result(T) -->

### Atlas::Result::Result(ErrorCode)

<!-- BEGIN HUMAN: Atlas::Result::Result(ErrorCode) -->
| Parameter | Description |
| --- | --- |
| `error` | |
<!-- END HUMAN: Atlas::Result::Result(ErrorCode) -->

### Atlas::Result::IsOk()

<!-- BEGIN HUMAN: Atlas::Result::IsOk() -->
<!-- END HUMAN: Atlas::Result::IsOk() -->

### Atlas::Result::Value()

<!-- BEGIN HUMAN: Atlas::Result::Value() -->
<!-- END HUMAN: Atlas::Result::Value() -->

### Atlas::Result::operator bool()

<!-- BEGIN HUMAN: Atlas::Result::operator bool() -->
<!-- END HUMAN: Atlas::Result::operator bool() -->
