# Safety

texturetime's unsafe native interop boundary is intentionally documented before
resource sharing is implemented.

## Safety invariants:

1. Device identity
   Any HAL texture wrapped into wgpu must originate from the same internal wgpu device.

2. Descriptor consistency
   Native texture format, size, dimension, mip count, sample count, and usage must match the wgpu TextureDescriptor.

3. Initialization
   Imported GPU resources must be initialized before they are exposed as wgpu textures.

4. Lifetime
   Native resources and shared handles must outlive all wgpu wrappers and GL write targets that refer to them.

5. Synchronization
   GL writes must complete before wgpu reads. wgpu reads must complete before GL reuses or overwrites the resource.

6. Ownership
   The crate must document whether a native resource is owned, borrowed, or reference-counted.

7. No arbitrary GLuint import
   A GLuint alone is never sufficient to prove ownership, shareability, descriptor compatibility, or synchronization.

8. No CPU fallback
   Unsupported interop paths must fail instead of silently falling back to CPU readback.

Phase 3 only probes whether a versioned adapter can reach the matching internal
wgpu-hal device. A successful probe does not prove that texture sharing is
implemented or safe to perform.
