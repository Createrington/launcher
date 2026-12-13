//! The launcher as a tool provider for an AI client that speaks the Model Context Protocol over stdio.

mod asked;
mod launcher;
mod line;
mod protocol;
mod told;
mod tools;

pub use asked::{Answer, Call};
pub use launcher::Launcher;
pub use line::{line_of, ARGUMENT};
pub use protocol::serve;
