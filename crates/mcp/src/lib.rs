//! The launcher as a tool provider for an AI client that speaks the Model Context Protocol over stdio.

mod asked;
mod asks;
mod change;
mod configuration;
mod launcher;
mod permission;
mod protocol;
mod relay;
mod start;
mod told;
mod tools;

pub use asked::{Answer, Call};
pub use asks::{Asks, ClientAsk};
pub use change::{ChangeShown, EntryShown, FileShown, ManualShown, UpdateShown};
pub use configuration::{configuration_of, ARGUMENT};
pub use launcher::Launcher;
pub use permission::{Asking, Player, ToolArea, Verdict, Window};
pub use protocol::{serve, Heard, Reached};
pub use relay::{answer_while_starting, unless_the_asker_leaves, Relay};
