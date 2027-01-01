---
title: Vectors and interpolation
when: you move or blend positions
tags: [math]
nav_order: 4
audience: public
---

# Vectors and interpolation

Use [Vector3](../api/Atlas.Math.Vector3.md) for positions and [Lerp](../api/Atlas.Math.Lerp.md) to blend them.

## Example

```cpp
Vector3 middle = Lerp(from, to, 0.5f);
```

> [!TIP]
> `Lerp` does not clamp `t`, so a value above 1 extrapolates.

## Example

The length of a sum: `(a + b).Length()`. The second heading with this name tests duplicate slugs.
