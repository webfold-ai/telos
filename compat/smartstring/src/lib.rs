//! String buffer API used by SWC's JSX entity reader, backed by `std::String`.
//!
//! This original Webfold implementation supports the resolved consumer's
//! `LazyCompact` mode, construction, character append, string borrowing and
//! formatting. It allocates on the heap; upstream inline-storage behavior and
//! additional APIs/features are outside this adapter's contract.

#![forbid(unsafe_code)]

#[cfg(not(feature = "std"))]
compile_error!("the Webfold SWC string adapter requires the std feature");

use std::fmt;
use std::marker::PhantomData;
use std::ops::Deref;

mod sealed {
    pub trait Mode {}
}

/// Supported storage-mode marker. External modes cannot implement this trait.
pub trait Mode: sealed::Mode {}

/// Compatibility marker for the mode selected by the resolved SWC lexer.
pub struct LazyCompact;

impl sealed::Mode for LazyCompact {}
impl Mode for LazyCompact {}

/// A UTF-8 string buffer for the supported SWC consumer API.
pub struct SmartString<M: Mode = LazyCompact> {
    text: String,
    mode: PhantomData<M>,
}

impl<M: Mode> Default for SmartString<M> {
    fn default() -> Self {
        Self {
            text: String::new(),
            mode: PhantomData,
        }
    }
}

impl<M: Mode> SmartString<M> {
    /// Append one Unicode scalar value without changing its UTF-8 encoding.
    pub fn push(&mut self, value: char) {
        self.text.push(value);
    }
}

impl<M: Mode> Deref for SmartString<M> {
    type Target = str;

    fn deref(&self) -> &str {
        self.text.as_str()
    }
}

impl<M: Mode> fmt::Display for SmartString<M> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.text, formatter)
    }
}
