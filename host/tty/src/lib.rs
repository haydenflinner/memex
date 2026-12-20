//! Nina's tty core: real processes on a real pseudo-terminal, parsed by
//! Alacritty's terminal library and projected as inspectable card data.

pub mod server;
pub mod session;

pub use session::{Frame, GridCell, GridSnapshot, Session, SessionConfig};
