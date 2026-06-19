# Apple Metal / IOSurface

Apple / Metal / IOSurface backend plan:

- This is the first planned backend implementation.
- IOSurface is the cross-API storage object.
- Metal texture creation from IOSurface is an internal backend step.
- GL wrapping is a separate future lifecycle step.
- wgpu wrapping is a separate future lifecycle step.
- No CPU fallback is allowed.
- Phase 9 creates an IOSurface-backed Metal texture only, inside the private backend module.

Phase 7 provides a private descriptor and construction recipe only. The recipe
is not a resource, does not own IOSurface or MTLTexture objects, and does not
prove runtime extension availability.

Phase 8 adds a crate-private texturetime-owned IOSurface allocation wrapper.
It does not create MTLTexture.
It does not wrap the resource with wgpu.
It does not create a GL write target.
It does not establish GPU synchronization.
The allocated IOSurface remains a private backend implementation detail.

Phase 9 creates an IOSurface-backed Metal texture internally.
It does not create wgpu::Texture.
It does not create a GL write target.
It does not establish GPU synchronization.
The Metal texture remains a private backend implementation detail.

Phase 10 adds the Apple wgpu wrapping preflight contract described in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md).
It does not create wgpu::Texture and does not call create_texture_from_hal.

Phase 11 initializes the IOSurface-backed Metal texture internally with a
one-time Metal render pass clear. It still does not create wgpu::Texture, GL
targets, or per-frame GPU synchronization.

Phase 12 wraps the initialized IOSurface-backed Metal texture as a private
wgpu::Texture. It still does not create a GL write target, does not implement
per-frame GPU synchronization, and does not expose a public SharedTexture.

Phase 13 adds the Apple GL write target recipe and gleam current-context
boundary described in [apple-gl.md](apple-gl.md). It does not create GL
textures or framebuffers.

Phase 14 creates the private macOS CGL IOSurface GL write target described in
[apple-gl.md](apple-gl.md). It creates internal GL texture and framebuffer
object names, but it does not perform GL producer writes or per-frame GPU
synchronization. iOS remains deferred.

Phase 15 adds the private macOS GL producer blit described in
[apple-gl.md](apple-gl.md). The blit writes from the current GL_READ_FRAMEBUFFER
into the private IOSurface-backed target and marks the resource as pending wgpu
synchronization. It still does not make wgpu reads safe and does not implement
per-frame GPU synchronization.

Phase 16 adds the private macOS GL-to-wgpu blocking synchronization barrier
described in [apple-gl.md](apple-gl.md). It waits for the pending GL write with
a GL fence/client-wait path and returns the backend sync state to Clean. It does
not expose public wgpu texture access or public SharedTexture construction.

Phase 17 adds the private wgpu read lease and TextureView creation described in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md). It creates a backend-private whole
2D texture view only after GL writes have been synchronized and AccessTracker
grants WgpuReading access. It does not create bind groups, samplers, render
passes, or public texture/view accessors.

Phase 18 adds the private sampled bind group package described in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md). It keeps the private read lease alive
while creating a private sampler, bind group layout, and bind group. It does
not create shaders, render pipelines, command encoders, queue submissions, or
public wgpu accessors.

Phase 19 adds the private sampled render pipeline package described in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md). It creates a private shader module,
pipeline layout, and render pipeline that match the Phase 18 bind group
contract. It does not create command encoders, render passes, draw calls, queue
submissions, presentation, or public wgpu accessors.

Phase 20 adds private render pass encoding described in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md). It records a fullscreen-triangle draw
into a caller-provided CommandEncoder and caller-provided output TextureView.
It does not create command encoders, submit queues, present surfaces, or expose
public wgpu accessors.

Phase 21 adds private command submission and blocking completion described in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md). It creates a backend-private command
encoder, encodes the private render pass, submits the command buffer to a
caller-provided Queue, and waits for completion. It does not acquire or present
surfaces, read back pixels, or expose public wgpu accessors.

Phase 22 adds private Apple frame orchestration described in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md). It composes the existing private GL
blit, GL-to-wgpu synchronization, binding package, pipeline package, and
submission helpers for one frame. It does not add new GPU primitives, acquire
surfaces, present, or expose public wgpu accessors.

Phase 23 adds private surface acquisition and present described in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md). It draws the private Apple frame
pipeline into a caller-owned, already-configured SurfaceTexture and presents
only after the private submission has completed. It does not create windows,
create surfaces, configure surfaces, read back pixels, or expose public wgpu
accessors.

Phase 24 adds the private Apple resource construction state model and
orchestration boundary described in [apple-wgpu-wrap.md](apple-wgpu-wrap.md).
Phase 25 resolves the Apple resource-chain ownership model by making the
private GL target own the backing wgpu/Metal/IOSurface chain, so the
construction pipeline can return an owning private target without unsafe
lifetime extension.

Phase 26 adds an experimental macOS-only public facade over the private Apple
path. It does not change construction, frame execution, or surface ownership:
the caller still owns and configures the Surface and owns the Queue. The
generic cross-platform SharedTextureBuilder API remains future work.

Construction step state:

1. Private Apple resource construction pipeline - implemented internally
   1.1 Allocate IOSurface - implemented internally
   1.2 Create Metal texture from IOSurface - implemented internally
   1.3 Validate wgpu wrapping preflight - implemented internally
   1.4 Initialize GPU resource contents - implemented internally via Metal render pass clear
   1.5 Create wgpu-hal Metal texture wrapper - implemented internally
   1.6 Wrap with wgpu::Texture - implemented internally
1.7 Create macOS GL write target - implemented internally
2. Private Apple frame orchestration - implemented internally
3. Private surface acquisition and present - implemented internally
4. Experimental macOS Apple public facade - implemented narrowly
5. Tao / window integration - future
6. Public SharedTexture API - future

On Apple hosts, the ignored allocation smoke test can be run manually:

```bash
cargo test -p texturetime-wgpu29 --target x86_64-apple-darwin -- --ignored
```

## Open questions

- Exact IOSurface allocation keys and pixel format values
- Whether GL wrapping will come from surfman-provided IOSurface or texturetime-owned IOSurface
- Whether Metal synchronization needs explicit command-buffer boundaries or additional fences
- Long-term stability of wgpu-hal Metal device access for creating the intermediate MTLTexture
- Whether a small ADR-backed bridge to the metal crate will be required in later wrapping phases
