#![forbid(unsafe_code)]
//! gleam adapter boundary for texturetime.
//!
//! Phase 2 fixes the type boundary for Servo's OpenGL wrapper without touching
//! GL texture objects, framebuffers, memory objects, or function loading.

/// Token representing that the associated GL context is current.
///
/// There is intentionally no public constructor in Phase 2. A later phase can
/// introduce an explicit backend-specific boundary once native interop is
/// designed.
#[derive(Debug)]
pub struct CurrentGlContextToken {
    _private: (),
}

/// Adapter boundary for a gleam GL wrapper and a current-context token.
#[derive(Clone, Copy)]
pub struct GleamAdapter<'a> {
    gl: &'a dyn gleam::gl::Gl,
    current_context: &'a CurrentGlContextToken,
}

impl<'a> GleamAdapter<'a> {
    /// Creates a gleam adapter boundary.
    ///
    /// The token is required so callers cannot accidentally treat an arbitrary
    /// GL wrapper reference as current-context state.
    pub fn new(gl: &'a dyn gleam::gl::Gl, current_context: &'a CurrentGlContextToken) -> Self {
        Self {
            gl,
            current_context,
        }
    }

    /// Returns the borrowed gleam GL wrapper.
    pub fn gl(&self) -> &'a dyn gleam::gl::Gl {
        self.gl
    }

    /// Returns the current-context token associated with this adapter.
    pub fn current_context(&self) -> &'a CurrentGlContextToken {
        self.current_context
    }
}

#[cfg(test)]
impl CurrentGlContextToken {
    fn for_tests() -> Self {
        Self { _private: () }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepts_current_context_token(_: &CurrentGlContextToken) {}

    #[test]
    fn current_context_token_is_constructible_only_for_tests() {
        let token = CurrentGlContextToken::for_tests();

        accepts_current_context_token(&token);
    }
}
