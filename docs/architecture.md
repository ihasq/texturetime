# Architecture

texturetime builds shared GPU targets for GL producers and wgpu consumers.
It is not an arbitrary existing GL texture importer.

```text
GL producer
   |
   | GPU blit / render
   v
texturetime-owned shared target
   |
   | backend-specific wrapping
   v
wgpu::Texture
   |
   v
wgpu final compositor / surface present
```

The crate is wgpu-first: final presentation is expected to happen through wgpu.
GPU blits or renders may still happen on the producer side; CPU readback does
not.

Phase 1 defines the public contract and pure Rust types. Native backend interop,
raw handles, GL function pointers, and wgpu-hal integration are intentionally
left for later phases.
