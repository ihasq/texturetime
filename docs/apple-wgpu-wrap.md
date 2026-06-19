# Apple wgpu Wrapping Preflight

Apple wgpu wrapping preflight:

Phase 10 does not call create_texture_from_hal.
Phase 10 does not create wgpu::Texture.
Phase 10 defines the safety proof required before wrapping.

Required proof:

1. The MTLTexture was created from the texturetime-owned IOSurface.
2. The MTLTexture was created using the same internal Metal device as the wgpu::Device.
3. The wgpu TextureDescriptor matches the MTLTexture descriptor.
4. The resource contents are initialized before wgpu observes the texture.
5. The IOSurface and MTLTexture outlive the future wgpu::Texture wrapper.
6. GL writes and wgpu reads are ordered by CPU access state and future GPU synchronization.

## Initialization Strategy

The resource must not be exposed to wgpu until it is initialized.

Potential future initialization strategies:

- Metal-side clear or blit into the IOSurface-backed texture
- GL producer writes the full texture before wgpu wrapping
- Explicit initialization step during backend construction

CPU readback or CPU staging fallback is not allowed.

Phase 10 implements none of these initialization strategies. IOSurface-backed
Metal textures remain `Uninitialized` after creation, so readiness reports are
expected to be `NotReady`.

Phase 11 should implement an explicit initialization step before wgpu wrapping.
