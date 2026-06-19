#![deny(unsafe_op_in_unsafe_fn)]
#![deny(clippy::undocumented_unsafe_blocks)]
//! gleam adapter boundary for texturetime.
//!
//! This crate fixes the type boundary for Servo's OpenGL wrapper without
//! touching GL texture objects, framebuffers, memory objects, or function
//! loading.

use std::{marker::PhantomData, rc::Rc};

/// Token representing that the associated GL context is current.
///
/// The token is intentionally not `Send` or `Sync`.
///
/// ```compile_fail
/// fn assert_send<T: Send>() {}
/// assert_send::<texturetime_gleam::CurrentGlContextToken>();
/// ```
///
/// ```compile_fail
/// fn assert_sync<T: Sync>() {}
/// assert_sync::<texturetime_gleam::CurrentGlContextToken>();
/// ```
#[derive(Debug)]
pub struct CurrentGlContextToken {
    _not_send_or_sync: PhantomData<Rc<()>>,
}

impl CurrentGlContextToken {
    /// Creates a token asserting that the intended GL context is current.
    ///
    /// # Safety
    ///
    /// The caller must guarantee that the intended GL context is current on the
    /// current thread for the duration in which this token is used.
    pub unsafe fn assume_current() -> Self {
        Self {
            _not_send_or_sync: PhantomData,
        }
    }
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

/// Current gleam GL context wrapper.
///
/// This skeleton keeps future GL calls tied to a current-context token, but
/// it does not perform any GL object operation.
pub struct GleamGlContext<'a> {
    gl: &'a dyn gleam::gl::Gl,
    _current: CurrentGlContextToken,
}

impl<'a> GleamGlContext<'a> {
    /// Creates a wrapper around a gleam GL object and current-context token.
    pub fn new(gl: &'a dyn gleam::gl::Gl, current: CurrentGlContextToken) -> Self {
        Self {
            gl,
            _current: current,
        }
    }

    /// Returns the borrowed gleam GL wrapper.
    pub fn gl(&self) -> &'a dyn gleam::gl::Gl {
        self.gl
    }

    /// Begins a CPU-side GL write access section.
    ///
    /// This does not call GL APIs and does not perform GPU synchronization.
    pub fn begin_write<'b>(
        &'b self,
        tracker: &'b texturetime_core::AccessTracker,
    ) -> Result<texturetime_core::GlWritePermit<'b>, texturetime_core::TextureTimeError> {
        tracker.begin_gl_write()
    }
}

#[cfg(test)]
impl CurrentGlContextToken {
    fn for_tests() -> Self {
        Self {
            _not_send_or_sync: PhantomData,
        }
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
