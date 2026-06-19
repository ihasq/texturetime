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

## Descriptor consistency

Descriptor consistency requires:

- same width and height
- 2D texture dimension
- one array layer unless explicitly extended later
- one mip level unless explicitly extended later
- sample_count = 1
- format mapping must match native allocation format
- wgpu usage must match the operations texturetime performs

Phase 4 dry-run plans fix the wgpu descriptor shape to:

- dimension = D2
- depth_or_array_layers = 1
- mip_level_count = 1
- sample_count = 1

Phase 3 only probes whether a versioned adapter can reach the matching internal
wgpu-hal device. A successful probe does not prove that texture sharing is
implemented or safe to perform.

## Access-state invariant

GL write and wgpu read access must not overlap.
The safe AccessTracker models this at runtime before backend-specific
synchronization is implemented.

AccessTracker is not a substitute for GPU synchronization.
It only models CPU-side API access ordering.
Backend implementations must still perform the required GPU signal/wait
operations.

## Backend module invariant

Raw native handles are implementation details.
They must not cross the public API boundary unless a future explicitly unsafe
API is designed and documented.

The construction description step must not allocate native resources.
It is safe to call during capability probing and dry-run planning.

## Apple backend invariants

- IOSurface ownership must be explicit.
- The IOSurface must outlive both Metal and GL wrappers.
- Metal texture descriptor must match the IOSurface allocation.
- The wgpu TextureDescriptor must match the Metal texture descriptor.
- The GL write target must refer to the same IOSurface-backed storage.
- CPU-side AccessTracker is not a replacement for GPU synchronization.

IOSurface allocation invariant:
A texturetime-owned IOSurface must be retained by the backend allocation wrapper
and must outlive any future Metal, GL, or wgpu wrapper derived from it.

Allocating IOSurface does not make the texture usable by wgpu or GL.
It only advances the lifecycle from Planned to AllocatedNative.

WrappedForMetal means an IOSurface-backed MTLTexture exists, but the resource
is not yet wrapped as wgpu::Texture and is not yet usable by GL.

IOSurface-backed Metal texture invariant:
The Metal texture must be created from the same IOSurface retained by the
allocation wrapper.
The IOSurface allocation wrapper must outlive the Metal texture wrapper.
The Metal texture descriptor must match the IOSurface descriptor and the future
wgpu TextureDescriptor.

Creating an MTLTexture does not make the resource usable by wgpu.
It only advances the Apple backend lifecycle to WrappedForMetal.

## wgpu wrapping invariant

A backend-native texture must not be passed to create_texture_from_hal until
device identity, descriptor consistency, resource initialization, lifetime, and
synchronization requirements have all been satisfied.

Uninitialized IOSurface-backed textures are not wgpu-safe.
A successful Metal texture creation is not sufficient proof that the resource
may be wrapped by wgpu.

## Initialization invariant

An IOSurface-backed Metal texture is considered initialized only after the
Metal initialization command buffer has completed successfully.
Creating IOSurface or MTLTexture objects is not sufficient.

The initialization clear is a backend-private GPU write.
It does not expose render-target usage through the public wgpu texture
descriptor.

## wgpu HAL wrapping invariant

The only permitted create_texture_from_hal call is inside the Apple backend
private wrapping function.
It must be preceded by device identity confirmation, descriptor consistency
validation, resource initialization, and lifetime ownership checks.

WrappedForWgpu is not equivalent to Ready.
The resource is not a usable cross-API shared texture until GL wrapping and GPU
synchronization are implemented.

## Apple GL write target invariant

A GL write target must refer to the same IOSurface-backed storage as the
private wgpu texture wrapper.
A current GL context token is required before any GL object may be created.
A planned GL write target recipe is not a GL resource and does not prove GPU
synchronization.

No arbitrary GLuint may be accepted as proof of IOSurface backing, ownership, or
synchronization.

macOS GL target invariant:
The GL texture must be bound from the same IOSurface-backed storage retained by
the Apple backend resource chain.
The GL framebuffer must attach that texture only after CGLTexImageIOSurface2D
succeeds.
The GL target is not public and does not prove cross-API synchronization.

GL object lifetime invariant:
GL object deletion requires a current compatible GL context.
texturetime ties the private macOS GL write target lifetime to a GleamGlContext
whose CurrentGlContextToken represents that current-context contract.

GL producer write invariant:
A successful GL blit writes into the IOSurface-backed GL target but does not by
itself make the private wgpu texture safe to read.
The resource must enter GlWritePendingWgpuSync until a backend synchronization
phase establishes visibility and ordering for wgpu.

Source framebuffer invariant:
texturetime does not own or import the source framebuffer.
The source must already be bound to GL_READ_FRAMEBUFFER by the GL producer.

GL-to-wgpu synchronization invariant:
A GL producer write is not visible to wgpu until the backend has completed the
GL-to-wgpu synchronization step and transitioned the resource from
GlWritePendingWgpuSync back to Clean.

The Phase 16 synchronization path is blocking and correctness-first.
It waits for GL fence completion on the CPU but does not read texture contents
back to the CPU.

AccessTracker is still CPU-side API ordering only.
The GL fence/client-wait path is the backend-private GPU completion barrier for
the macOS GL-to-wgpu direction.

## wgpu read lease invariant

A private wgpu read lease may only be created when the resource is Clean,
initialized, owned by texturetime, and the AccessTracker grants WgpuReading
access.

TextureView creation is not public access.
The view is a private backend object and must not outlive the resource chain
that owns the underlying IOSurface, Metal texture, and wgpu texture.

Clean does not mean there is no need for CPU-side access control.
AccessTracker still prevents overlapping GL writes and wgpu reads.

## sampled binding package invariant

A private sampled bind group package must keep the wgpu read lease alive for at
least as long as the BindGroup may reference the TextureView.

BindGroup creation is not rendering.
It does not submit GPU work and does not make the object public.

The package lifetime is also the wgpu read access lifetime.
GL writes must not begin while the sampled binding package is alive.

## render pipeline package invariant

A private render pipeline package must use the same bind group layout contract
as the private sampled binding package.

Render pipeline creation is not rendering.
It does not access the texture contents, does not submit GPU work, and does
not make private handles public.

## render pass encoding invariant

Private render pass encoding may only borrow a live sampled binding package,
which keeps the wgpu read lease alive for the duration of encoding.

Encoding a render pass is not submission.
The command buffer is not executed until a future caller submits it.

The output view is caller-owned.
texturetime does not present, own, or read back the output target in Phase 20.

## wgpu submission invariant

After commands that sample the private IOSurface-backed texture are submitted,
the resource must be treated as WgpuReadPendingGlSync until submission
completion is proven.

The sampled binding package and its read lease must remain alive until
completion is proven. Otherwise GL writes could overlap with GPU reads.

Blocking Device::poll is a correctness-first completion proof.
It may stall the CPU, but it does not read texture contents back to the CPU.

## frame orchestration invariant

The frame orchestration function must not bypass the lower-level helper
invariants. It must move through GL write, GL-to-wgpu synchronization, wgpu
read lease, render pass submission, and completion proof in that order.

A failed frame must leave the resource in a state that prevents unsafe future
access. Timeouts must not be converted to Clean.

Frame orchestration still does not make private handles public.
It is an internal composition of backend-private operations.

## surface frame invariant

Surface presentation may only happen after the private frame pipeline has
submitted and completed rendering into the acquired SurfaceTexture's view.

A failed frame after surface acquisition must not be presented.
Dropping the acquired SurfaceTexture without present is the failure path.

texturetime does not own or configure the Surface in Phase 23.
The caller remains responsible for surface creation, configuration, resize
handling, and device/queue ownership.

## construction pipeline invariant

The construction pipeline must not bypass lower-level safety checks.
It must construct IOSurface, Metal texture, wgpu wrapper, and GL target in the
documented order.

Construction success does not imply any frame has been rendered.
It only establishes the private resource chain in a Clean, initialized, idle
state.

The construction pipeline must not use unsafe lifetime extension to return a
resource chain.
If the ownership graph cannot be represented safely, the phase must stop and
document an ADR.

## ownership-chain invariant

The macOS Apple GL target owns the backing wgpu/Metal/IOSurface chain.
Read leases borrow the owning GL target.
No self-referential owner/borrower aggregate is allowed.

During target drop, GL framebuffer and texture objects are deleted while the
backing IOSurface/Metal/wgpu chain is still alive. The backing resources then
drop normally through ordinary Rust ownership.

## experimental public API invariant

The experimental macOS public API may expose only opaque safe Rust objects.
It must not expose raw GL, Apple, or wgpu resource handles.

The frame method assumes the GL producer has already bound the intended source
to GL_READ_FRAMEBUFFER. texturetime does not import or own the source
framebuffer.
