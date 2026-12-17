//! Everything that touches the OS. The UI crate never calls Win32 directly,
//! so a toolkit failure costs us the UI only.
pub mod claude_usage;
pub mod palette;
pub mod state;

#[cfg(windows)]
extern crate windows_core;
#[cfg(windows)]
pub mod win;
