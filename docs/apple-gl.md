# Apple GL Write Target

Apple GL write target plan:

- Phase 16 implements a private macOS GL-to-wgpu blocking synchronization barrier.
- Phase 17 can create a private wgpu read lease after that barrier returns the state to Clean.
- Phase 18 can create a private wgpu sampled binding package from that read lease.
- It creates a GL texture and framebuffer internally on macOS only.
- It can blit color from the currently-bound read framebuffer into the private target.
- It can wait for the pending GL write before future private wgpu reads.
- It does not implement optimized asynchronous cross-API synchronization.
- It does not expose a public wgpu texture.
- It does not expose GL object ids publicly.
- macOS planned path is CGLTexImageIOSurface2D.
- iOS OpenGL ES IOSurface binding is deferred.
- GL context currentness is represented by texturetime-gleam's CurrentGlContextToken.
- The GL write target will write into the same IOSurface-backed storage already wrapped privately for wgpu.
- CPU fallback is not allowed.

The Apple GL recipe lives in texturetime-wgpu29 because the IOSurface-backed
resource owners are private to that crate.
The dependency on texturetime-gleam is optional and only used to prove that a
Servo-compatible current GL context token exists.
The same apple-gl-gleam feature enables the gleam GL API in texturetime-wgpu29
for private object creation and OpenGL constants; the facade crate does not
depend on gleam directly.

Phase 14 calls CGLTexImageIOSurface2D only inside the private macOS
texturetime-wgpu29 backend implementation. It still does not call CoreVideo
OpenGL ES texture cache APIs, does not perform blits or producer writes, and
does not expose GL object names outside the crate.

Phase 15 implements a private macOS GL producer blit from the current
GL_READ_FRAMEBUFFER into the texturetime-owned IOSurface-backed GL target.
It does not make the resource safe for wgpu reads. After a successful GL blit,
the resource enters GlWritePendingWgpuSync. A future phase must establish GPU
synchronization before wgpu reads.

The source framebuffer id is not accepted by texturetime. The GL producer must
bind the desired source to GL_READ_FRAMEBUFFER before calling the private blit
operation. The destination is always the full texturetime-owned target surface;
partial destination writes are deferred to a later phase.

Phase 15 does not use glFlush, glFinish, GL fence objects, MTLSharedEvent, CPU
readback, or staging buffers. AccessTracker is used only for CPU-side API
ordering and does not make GL writes visible to wgpu.

Phase 16 implements a private macOS GL-to-wgpu blocking synchronization
barrier. After a successful GL producer blit, the resource is
GlWritePendingWgpuSync. The synchronization step inserts a GL fence and blocks
with glClientWaitSync. Only after the fence is signaled may the backend mark
the state Clean again.

This is a correctness-first blocking synchronization path. It may stall the CPU.
It is not CPU readback. It is not an optimized asynchronous cross-API
synchronization protocol. It does not expose a public wgpu texture.

glFlush alone is not used as a completion proof. glFinish is not used.

GL target creation temporarily mutates current GL binding state. The
implementation saves and restores framebuffer and texture-rectangle bindings as
part of target creation. During creation, callers should still treat the
current GL context as temporarily owned by texturetime.

GL object cleanup is tied to the borrowed GleamGlContext. The private target
owner deletes its framebuffer and texture in Drop, relying on the
CurrentGlContextToken contract that the compatible context remains current for
the lifetime of the GleamGlContext. No explicit public destroy API exists.

## Platform Plan

macOS:

- Binding path: CGLTexImageIOSurface2D
- Texture target: texture rectangle
- Requires a current GL context token
- Requires CGLGetCurrentContext to return a non-null current context
- Creates a private GL texture and framebuffer
- Checks framebuffer completeness before returning a target owner
- Provides a private full-surface color blit from current GL_READ_FRAMEBUFFER
- Marks the resource GlWritePendingWgpuSync after a successful blit
- Provides a private blocking GL fence/client-wait barrier that returns the state to Clean
- Texture rectangle coordinate and sampling semantics are a future API note

iOS:

- OpenGL ES IOSurface binding is deferred
- Phase 14 returns an unavailable/deferred preflight state instead of guessing an API path

## Readiness

GL write target readiness means ready to create a GL write target. It does not
mean a producer write has happened, and it does not prove GL/wgpu GPU
synchronization.

Ready preflight requires:

- private Apple resource lifecycle is WrappedForWgpu
- resource ownership is TextureTimeOwned
- resource initialization is Initialized
- macOS binding path is planned
- current GL context evidence exists
- CPU-side access state is Idle when an AccessTracker is supplied
- synchronization is planned
- CPU fallback is false

Readiness is not final shared texture readiness. A created private GL write
target still needs per-frame GL/wgpu GPU synchronization before the resource can
be Ready.

## Producer Blit

The Phase 15 blit operation is crate-private and macOS-only. It:

- requires the private target lifecycle to be WrappedForGl
- requires ResourceInitialization::Initialized
- requires CrossApiSyncState::Clean before the blit
- acquires an AccessTracker GL write permit
- preserves GL draw/read framebuffer binding state
- binds the private target FBO as GL_DRAW_FRAMEBUFFER
- leaves the current GL_READ_FRAMEBUFFER as the source
- performs a color-only full-surface destination blit
- checks GL error state after the blit
- sets CrossApiSyncState::GlWritePendingWgpuSync on success

The operation is not a synchronization primitive. The private wgpu texture must
not be read until a later backend synchronization phase clears the pending state.

## GL-to-wgpu Synchronization

The Phase 16 synchronization operation is crate-private and macOS-only. It:

- requires the private target lifecycle to be WrappedForGl
- requires ResourceInitialization::Initialized
- requires CrossApiSyncState::GlWritePendingWgpuSync before waiting
- requires AccessTracker state to be Idle
- requires a nonzero finite timeout configuration
- verifies that CGL has a current context
- creates a GL fence
- waits with glClientWaitSync and GL_SYNC_FLUSH_COMMANDS_BIT
- deletes the GL sync object on every path after creation
- sets CrossApiSyncState::Clean only after a successful wait

Timeout or wait failure leaves the target in GlWritePendingWgpuSync. Clean means
the pending GL producer write has passed the private macOS barrier for future
backend operations. It is not public SharedTexture readiness and it does not
make private handles public.

## Private wgpu Read Lease

After Phase 16 synchronization returns the resource to Clean, Phase 17 can
create a private wgpu read lease.

The GL target remains private. The read lease does not allow a new GL write
while it is active because AccessTracker is in WgpuReading state.

The lease creates a private TextureView over the whole 2D texture only. It does
not create bind groups, samplers, render passes, command encoders, queue
submissions, or any public texture/view accessor.

## Private sampled binding package

After GL-to-wgpu synchronization returns the resource to Clean, the Apple
backend may create a private wgpu sampled binding package.

This package is private and temporary. It contains the private read lease,
TextureView, Sampler, BindGroupLayout, and BindGroup. It is not a public
SharedTexture API. It is not a render pass.

The package keeps the read lease alive, so AccessTracker remains in
WgpuReading state while the package exists. A new GL write cannot begin during
that lifetime.

## Private sampled render pipeline package

Phase 19 does not change GL behavior. The GL target, GL blit, and GL-to-wgpu
synchronization remain private backend steps.

The new render pipeline package is private and only prepares future wgpu-side
sampling. It does not create a command encoder, begin a render pass, draw,
submit GPU work, present a surface, or expose any wgpu object publicly.

## Private sampled render pass encoding

Phase 20 does not change GL behavior. The GL target, GL blit, and
GL-to-wgpu synchronization remain private backend steps.

The render pass encoding only reads the synchronized private wgpu texture. It
uses the private sampled binding package and private sampled render pipeline
package to record a fullscreen-triangle draw into a caller-provided
CommandEncoder and caller-provided output TextureView.

Phase 20 does not create a command encoder, submit a queue, present a surface,
perform CPU readback, or expose wgpu objects publicly.

## Private wgpu submission completion

Phase 21 protects future GL writes by marking the resource
WgpuReadPendingGlSync while the submitted wgpu read pass may still be
executing.

A GL producer must not write again until the backend has returned the resource
to Clean.

This does not change the GL target, blit, or GL-to-wgpu synchronization path.
It only records and submits the private wgpu sampling pass and waits for
completion.

## Private Apple frame pipeline

Phase 22 drives one private frame from GL producer blit through wgpu submission
completion. The source framebuffer is still the caller-bound
GL_READ_FRAMEBUFFER.

No arbitrary source framebuffer id or texture id is imported by texturetime.
Surface acquisition, surface present, public SharedTexture construction, and
CPU readback remain out of scope.

## Private surface frame output

Phase 23 does not change GL behavior.
The GL producer source is still the caller-bound GL_READ_FRAMEBUFFER.
The new surface helper only provides a wgpu output target for the private frame
pipeline.

The helper receives a caller-owned, already-configured wgpu Surface and Queue.
It does not import a GL source object, configure a surface, create a window, or
change the GL producer contract.

## Private resource construction

Phase 24 may create the private macOS GL write target as part of resource
construction. Phase 25 resolves the resource-chain ownership model by making
the GL target own the private wgpu/Metal/IOSurface backing chain.

It still does not perform GL producer writes. The source framebuffer remains
caller-bound during later frame execution.

The lower-level macOS GL target creation helper remains the only place that
binds the IOSurface-backed storage to the private GL texture/FBO.

## Experimental public boundary

Phase 26 does not change GL object ownership or source framebuffer handling.
The experimental macOS public method still uses the caller-bound
GL_READ_FRAMEBUFFER as the producer source and does not accept arbitrary source
framebuffer ids or texture ids.
