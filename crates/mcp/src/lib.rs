//! The launcher as a tool provider for an AI client that speaks the Model Context Protocol over stdio.

mod asked;
mod configuration;
mod launcher;
mod protocol;
mod relay;
mod told;
mod tools;

pub use asked::{Answer, Call};
pub use configuration::{configuration_of, ARGUMENT};
pub use launcher::Launcher;
pub use protocol::serve;
pub use relay::{answer_while_starting, relayed};
