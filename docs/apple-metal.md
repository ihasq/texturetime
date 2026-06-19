# Apple Metal / IOSurface

Apple / Metal / IOSurface backend plan:

- This is the first planned backend implementation.
- IOSurface is the cross-API storage object.
- Metal texture creation from IOSurface is a future construction step.
- GL wrapping is a separate future lifecycle step.
- wgpu wrapping is a separate future lifecycle step.
- No CPU fallback is allowed.
- Phase 7 does not allocate IOSurfaces or create MTLTextures.

Phase 7 provides a private descriptor and construction recipe only. The recipe
is not a resource, does not own IOSurface or MTLTexture objects, and does not
prove runtime extension availability.

Construction steps:

1. Allocate IOSurface
2. Create Metal texture from IOSurface
3. Create wgpu-hal Metal texture wrapper
4. Wrap with wgpu::Texture
5. Create GL write target
6. Establish GPU synchronization

## Open questions

- Exact IOSurface allocation keys and pixel format values
- Whether GL wrapping will come from surfman-provided IOSurface or texturetime-owned IOSurface
- Whether Metal synchronization needs explicit command-buffer boundaries or additional fences
- Exact wgpu-hal Metal texture wrapper API for wgpu 29
