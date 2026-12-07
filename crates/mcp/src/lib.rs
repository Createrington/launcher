//! The launcher as a tool provider for an AI client that speaks the Model Context Protocol over stdio.

mod protocol;
mod tools;

pub use protocol::serve;
pub use tools::{Answer, Asked, Call};
