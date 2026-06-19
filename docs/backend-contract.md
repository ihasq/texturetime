# Backend Contract

Phase 6 defines backend implementation boundaries before native construction is
implemented.

Backend implementation contract:

- backend modules are private implementation details
- raw native handles must not appear in public API
- native resources must be texturetime-owned unless an explicit unsafe escape hatch is designed
- native resource construction must not happen during dry-run planning
- GL wrapping and wgpu wrapping are separate lifecycle steps
- CPU fallback is not allowed
- AccessTracker models CPU-side access ordering only
- backend implementations must still implement GPU synchronization

NativeConstructionPlan is crate-private. Public callers may only inspect
NativeConstructionPlanDescription, which is a dry-run description and not a
resource.

Native allocation may happen in backend-private modules only.
Allocated native resources must not cross the public API boundary.
Backend-private allocation is not equivalent to SharedTexture construction.

Backend-private native wrapping may create API-specific views of an allocated
native resource.
Such wrappers must remain private until a backend-neutral SharedTexture
abstraction is complete.

Backend-private API-specific wrappers must pass a wrapping preflight before
being exposed to wgpu.
The preflight is not a wgpu texture creation step.

Backend-private initialization may use backend-specific GPU commands.
Such initialization must not imply public rendering capability unless the public
wgpu descriptor exposes that usage.

Initialization is separate from per-frame synchronization.
A one-time initialization wait is allowed only to establish initial contents.

Backend-private wgpu wrapping may create a wgpu::Texture only after the backend
has proven device identity, descriptor consistency, initialization, ownership,
and lifetime invariants.
The resulting wrapper must remain private until the backend-neutral
SharedTexture abstraction is complete.

Backend-private GL wrapping must be modeled separately from wgpu wrapping.
A resource that is WrappedForWgpu is not Ready until GL wrapping and GPU
synchronization are also implemented.

Backend-private GL resource creation may create API-specific object names.
Those names must remain private and must not be accepted from users as
arbitrary GLuint imports.

GL write target creation is separate from GL producer writes and from GPU
synchronization.

Backend-private GL writes must update cross-API sync state.
A GL write operation is separate from the future synchronization operation that
makes the result visible to wgpu.

Backend write APIs must not accept arbitrary GL texture ids as imported shared
resources.

Backend-private cross-API synchronization must explicitly update
CrossApiSyncState.
A backend may use a blocking correctness-first path before optimized
asynchronous synchronization exists, but it must not describe that path as
zero-copy or non-blocking.

Synchronization completion is separate from public texture access.
A Clean sync state does not by itself make private handles public.

Backend-private read leases may expose API-specific views internally only while
runtime access state allows the operation.
A private read lease is not a public SharedTexture API.

Texture view creation must remain separated from bind group, render pass, and
compositor integration.

Backend-private binding packages may contain API-specific bind groups,
samplers, and layouts. These objects must remain private until a
backend-neutral rendering or presentation abstraction exists.

Bind group creation must remain separated from render pass execution and queue
submission.

Backend-private render pipeline packages may contain shader modules, pipeline
layouts, and render pipelines. These objects must remain private until a
backend-neutral rendering abstraction exists.

Pipeline creation must remain separated from render pass execution and queue
submission.

Backend-private render pass encoding may record commands into a caller-provided
encoder and output view.
It must remain separated from command encoder creation, queue submission, and
surface presentation.

Render pass encoding must not detach private bind groups or texture views from
their read lease.

Backend-private command submission may use caller-provided queues and output
views. Submission must remain separated from surface acquisition and
presentation.

If a backend submits GPU reads from the shared resource, it must prevent GL
writes until completion is proven.

Backend-private frame orchestration may compose lower-level backend operations.
It must not introduce new raw handle exposure or bypass per-stage validation.

Frame orchestration is separate from surface acquisition and presentation.

Backend-private surface frame helpers may acquire and present a caller-provided
already-configured Surface, but they must not create windows, configure
surfaces, or expose surface textures publicly.

Surface integration is separate from public SharedTexture construction.

Backend-private construction pipelines may compose lower-level construction
helpers. They must not introduce new raw handle exposure, new GPU operations,
or public resource handles.

Construction is separate from frame execution, surface presentation, and public
SharedTexture construction.

Backend-private resource aggregates must use ordinary Rust ownership.
They must not use lifetime extension or self-referential patterns to expose
internal handles.

Backend-specific experimental public APIs must remain narrower than the
eventual cross-platform SharedTexture API.
They may expose safe wgpu objects supplied by the caller, such as Surface and
Queue, but must not expose raw native resource handles or imported GL object
ids.

The first planned backend recipe is documented in
[apple-metal.md](apple-metal.md).
Apple wgpu wrapping preflight is documented in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md).
Apple GL write target planning and private macOS target creation are documented in
[apple-gl.md](apple-gl.md).

A construction description is not runtime capability proof. Runtime extension
probing is a later phase.

Planned implementation order:

1. Metal / IOSurface
2. Vulkan / external memory fd
3. Dx12 / D3D11-D3D12 shared handle
