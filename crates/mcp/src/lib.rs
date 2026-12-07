//! The launcher as a tool provider for an AI client that speaks the Model Context Protocol over stdio.

mod launcher;
mod protocol;
mod tools;

pub use launcher::Launcher;
pub use protocol::serve;
pub use tools::{Answer, Call};
