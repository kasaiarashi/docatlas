---
symbol: Atlas::Math::Lerp
kind: function
module: Math
header: atlas/math/Vector.h
audience: public
hash: 78dee3397385dbf40c918d35e7068e846bcd9d89373984b7e851675080a2dd75
needs-review: true
---

# Atlas::Math::Lerp

<!-- BEGIN GENERATED: signature -->
```cpp
float Lerp(float a, float b, float t);
Vector3 Lerp(const Vector3& a, const Vector3& b, float t);
template <typename T> T Lerp(const T& a, const T& b, double t);
```
<!-- END GENERATED: signature -->

<!-- BEGIN HUMAN: Atlas::Math::Lerp -->
All overloads extrapolate when `t` is outside 0 to 1.
<!-- END HUMAN: Atlas::Math::Lerp -->

## Members

<!-- BEGIN GENERATED: members -->
### Atlas::Math::Lerp(float, float, float)

```cpp
float Lerp(float a, float b, float t);
```

Linear interpolation. `t` is not clamped.

### Atlas::Math::Lerp(const Vector3&, const Vector3&, float)

```cpp
Vector3 Lerp(const Vector3& a, const Vector3& b, float t);
```

### Atlas::Math::Lerp(const T&, const T&, double)

```cpp
template <typename T> T Lerp(const T& a, const T& b, double t);
```
<!-- END GENERATED: members -->

## Member Documentation

### Atlas::Math::Lerp(float, float, float)

<!-- BEGIN HUMAN: Atlas::Math::Lerp(float, float, float) -->
| Parameter | Description |
| --- | --- |
| `a` | |
| `b` | |
| `t` | |
<!-- END HUMAN: Atlas::Math::Lerp(float, float, float) -->

### Atlas::Math::Lerp(const Vector3&, const Vector3&, float)

<!-- BEGIN HUMAN: Atlas::Math::Lerp(const Vector3&, const Vector3&, float) -->
| Parameter | Description |
| --- | --- |
| `a` | |
| `b` | |
| `t` | |
<!-- END HUMAN: Atlas::Math::Lerp(const Vector3&, const Vector3&, float) -->

### Atlas::Math::Lerp(const T&, const T&, double)

<!-- BEGIN HUMAN: Atlas::Math::Lerp(const T&, const T&, double) -->
| Parameter | Description |
| --- | --- |
| `a` | |
| `b` | |
| `t` | |
<!-- END HUMAN: Atlas::Math::Lerp(const T&, const T&, double) -->
