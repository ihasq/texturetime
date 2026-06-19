# Apple wgpu Wrapping Preflight

Apple wgpu wrapping preflight:

Phase 10 does not call create_texture_from_hal.
Phase 10 does not create wgpu::Texture.
Phase 10 defines the safety proof required before wrapping.

Phase 11 initializes the IOSurface-backed Metal texture with a Metal render
pass clear.
It still does not create wgpu::Texture.
It still does not call create_texture_from_hal.
It still does not create a GL write target.
It still does not implement per-frame GPU synchronization.

Required proof:

1. The MTLTexture was created from the texturetime-owned IOSurface.
2. The MTLTexture was created using the same internal Metal device as the wgpu::Device.
3. The wgpu TextureDescriptor matches the MTLTexture descriptor.
4. The resource contents are initialized before wgpu observes the texture.
5. The IOSurface and MTLTexture outlive the future wgpu::Texture wrapper.
6. GL writes and wgpu reads are ordered by CPU access state and future GPU synchronization.

## Initialization Strategy

The resource must not be exposed to wgpu until it is initialized.

Implemented:

- Metal-side render pass clear

Future:

- GL producer writes the full texture before wgpu wrapping
- explicit backend construction initialization variants

CPU readback or CPU staging fallback is not allowed.

Phase 11 uses a backend-private Metal render pass clear as a one-time
initialization write. The Apple Metal texture descriptor has render-target
usage internally for this clear, but the public wgpu descriptor remains
sample-only with `TEXTURE_BINDING`.

The blocking wait is used only to prove that the initialization clear has
completed before the resource may be considered initialized. It is not a CPU
readback fallback and must not become a per-frame synchronization path.

Wrap-ready is not SharedTexture-ready. `WgpuWrapReadiness::Ready` only means a
later phase may attempt wgpu wrapping preflight; it does not mean GL wrapping,
per-frame GPU synchronization, or public `SharedTexture` construction exists.
