---
title: Pack asset files
when: you build an asset archive with the Python tools
tags: [tools, python]
nav_order: 5
audience: public
---

# Pack asset files

The [Packer](../api/atlas_tools.packer.Packer.md) writes one archive.

```python
packer = Packer()
packer.add("hero.mesh")
```

## Checklist

- [x] The source files exist.
- [ ] The archive is smaller than 2 GB.
